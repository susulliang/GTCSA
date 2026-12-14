use crate::bots::Bot;
use crate::explosives::ExplosivesSystem;
use crate::menu::{
    SINGLE_PLAYER_MODES, SettingsItem, SettingsValues, SplashItem, SplashMenu, SplashScreen,
};
use crate::modes::{
    CoopSiegeState, GunRaceState, HUNT_TARGET_COUNT, HuntPhase, HuntState, RAID_EXTRACT_SECS,
    RaidPhase, RaidState, SIEGE_CORE_MAX_HP, SIEGE_WAVES, SiegePhase,
};
use crate::net_client::CharacterChoice;
use crate::player::LocalPlayer;
use crate::remote_players::RemotePlayer;
use crate::state::{MatchState, RoundPhase};
use engine_core::{GameMode, ModeConfig, ModeStateSnapshot};
use engine_render::Hud2d;
use glam::{Mat4, Vec3, Vec4};
use std::collections::HashMap;

const NEON_TEAL: [f32; 4] = [0.25, 1.0, 0.65, 1.0];
const NEON_AMBER: [f32; 4] = [1.0, 0.78, 0.28, 1.0];
const NEON_MAGENTA: [f32; 4] = [0.95, 0.25, 0.62, 1.0];
const MUTED_TEXT: [f32; 4] = [0.62, 0.72, 0.82, 1.0];

fn text_width(text: &str, scale: f32) -> f32 {
    text.chars().count() as f32 * 6.0 * scale
}

/// Full-screen pre-game splash menu (Single Player / Multiplayer / Settings).
pub fn build_splash_menu(
    hud: &mut Hud2d,
    size: (u32, u32),
    menu: &SplashMenu,
    settings: &SettingsValues,
) {
    hud.clear();
    let w = size.0 as f32;
    let h = size.1 as f32;

    hud.push_rect(0.0, 0.0, w, h, [0.012, 0.018, 0.030, 0.94]);
    hud.push_rect(0.0, 0.0, 6.0, h, [0.10, 0.90, 0.70, 0.90]);
    hud.push_rect(0.0, h - 4.0, w, 4.0, NEON_MAGENTA);

    let x = (w * 0.10).clamp(56.0, 180.0);
    hud.push_text(x, 64.0, 8.0, "GTCSA", [0.95, 0.98, 1.0, 1.0]);
    hud.push_text(
        x + 6.0,
        132.0,
        2.2,
        "CYBERPUNK HONG KONG TACTICAL SHOOTER",
        NEON_TEAL,
    );
    hud.push_text(
        x + 6.0,
        160.0,
        1.6,
        "CS3 ENGINE - RUST + WGPU - 128 HZ FIXED STEP",
        MUTED_TEXT,
    );

    match menu.screen() {
        SplashScreen::Main => draw_splash_main(hud, size, menu, x),
        SplashScreen::ModeSelect => draw_mode_select_page(hud, size, menu, x),
        SplashScreen::Settings => draw_settings_page(hud, size, menu, settings, x),
    }

    hud.push_rect(0.0, h - 42.0, w, 42.0, [0.03, 0.05, 0.08, 0.92]);
    let footer = match menu.screen() {
        SplashScreen::Main => "UP/DOWN SELECT   ENTER CONFIRM   ESC QUIT",
        SplashScreen::ModeSelect => "UP/DOWN SELECT MODE   ENTER START   ESC BACK",
        SplashScreen::Settings => "UP/DOWN SELECT   LEFT/RIGHT ADJUST   [R] RESET   ENTER/ESC BACK",
    };
    hud.push_text(x, h - 27.0, 1.6, footer, [0.55, 0.66, 0.78, 1.0]);
    let ver = "GTCSA 0.2.1 - CS3";
    hud.push_text(
        w - x - text_width(ver, 1.4),
        h - 25.0,
        1.4,
        ver,
        [0.45, 0.55, 0.66, 1.0],
    );
}

fn draw_splash_main(hud: &mut Hud2d, size: (u32, u32), menu: &SplashMenu, x: f32) {
    let w = size.0 as f32;
    let h = size.1 as f32;
    let row_w = 560.0_f32.min(w - x * 2.0).max(340.0);
    let row_h = 58.0;
    let gap = 16.0;
    let list_y = (h * 0.34).max(196.0);

    for (idx, item) in SplashItem::ALL.iter().enumerate() {
        let y = list_y + idx as f32 * (row_h + gap);
        let selected = idx == menu.splash_index();
        let bg = if selected {
            [0.06, 0.20, 0.17, 0.96]
        } else {
            [0.035, 0.055, 0.085, 0.86]
        };
        hud.push_rect(x, y, row_w, row_h, bg);
        hud.push_rect(
            x,
            y,
            row_w,
            2.0,
            if selected {
                NEON_TEAL
            } else {
                [0.10, 0.16, 0.22, 0.9]
            },
        );
        if selected {
            hud.push_rect(x, y, 6.0, row_h, NEON_TEAL);
        }
        let label_col = if selected {
            [0.85, 1.0, 0.92, 1.0]
        } else {
            [0.80, 0.86, 0.94, 1.0]
        };
        hud.push_text(x + 26.0, y + 16.0, 3.0, item.label(), label_col);
        let num = format!("[{}]", idx + 1);
        hud.push_text(
            x + row_w - 20.0 - text_width(&num, 1.9),
            y + 22.0,
            1.9,
            &num,
            if selected { NEON_AMBER } else { MUTED_TEXT },
        );
    }

    let desc_y = list_y + 3.0 * (row_h + gap) + 6.0;
    if desc_y + 44.0 < h - 46.0 {
        let desc = menu.selected_item().description();
        hud.push_rect(x, desc_y, row_w, 34.0, [0.03, 0.05, 0.08, 0.88]);
        hud.push_rect(x, desc_y, 3.0, 34.0, NEON_AMBER);
        hud.push_text(x + 16.0, desc_y + 11.0, 1.7, desc, [0.90, 0.94, 1.0, 1.0]);
    }

    // Right-hand info column: engine/session summary.
    let panel_x = x + row_w + 48.0;
    if panel_x + 220.0 < w {
        hud.push_rect(
            panel_x,
            list_y,
            300.0,
            3.0 * (row_h + gap) - gap,
            [0.03, 0.05, 0.08, 0.80],
        );
        hud.push_text(panel_x + 20.0, list_y + 18.0, 2.0, "SESSION", NEON_MAGENTA);
        let lines = [
            "MODE  OFFLINE OR ONLINE",
            "MAP   HK CYBERPUNK",
            "TICK  128 HZ SIMULATION",
            "INPUT 3RD PERSON TACTICAL",
        ];
        for (i, line) in lines.iter().enumerate() {
            hud.push_text(
                panel_x + 20.0,
                list_y + 54.0 + i as f32 * 26.0,
                1.5,
                line,
                MUTED_TEXT,
            );
        }
        hud.push_rect(
            panel_x + 20.0,
            list_y + 180.0,
            260.0,
            2.0,
            [0.10, 0.18, 0.24, 1.0],
        );
        hud.push_text(
            panel_x + 20.0,
            list_y + 200.0,
            1.5,
            "SELECT A MODE TO BEGIN",
            [0.55, 0.95, 0.72, 1.0],
        );
    }
}

fn draw_mode_select_page(hud: &mut Hud2d, size: (u32, u32), menu: &SplashMenu, x: f32) {
    let w = size.0 as f32;
    let h = size.1 as f32;
    let row_w = 560.0_f32.min(w - x * 2.0).max(340.0);
    let row_h = 58.0;
    let gap = 16.0;
    let list_y = (h * 0.34).max(210.0);

    hud.push_text(x, list_y - 42.0, 2.3, "SINGLE PLAYER", NEON_AMBER);
    hud.push_text(
        x + text_width("SINGLE PLAYER", 2.3) + 18.0,
        list_y - 38.0,
        1.5,
        "OFFLINE MATCH AGAINST TACTICAL BOTS",
        MUTED_TEXT,
    );

    let descriptions = [
        "CLASSIC BOMB DEFUSAL VS BOTS",
        "ONE LIFE PVE BOUNTY - THREE TARGETS",
    ];
    for (idx, mode) in SINGLE_PLAYER_MODES.iter().enumerate() {
        let y = list_y + idx as f32 * (row_h + gap);
        let selected = idx == menu.mode_index();
        let bg = if selected {
            [0.06, 0.20, 0.17, 0.96]
        } else {
            [0.035, 0.055, 0.085, 0.86]
        };
        hud.push_rect(x, y, row_w, row_h, bg);
        hud.push_rect(
            x,
            y,
            row_w,
            2.0,
            if selected {
                NEON_TEAL
            } else {
                [0.10, 0.16, 0.22, 0.9]
            },
        );
        if selected {
            hud.push_rect(x, y, 6.0, row_h, NEON_TEAL);
        }
        let label_col = if selected {
            [0.85, 1.0, 0.92, 1.0]
        } else {
            [0.80, 0.86, 0.94, 1.0]
        };
        hud.push_text(x + 26.0, y + 14.0, 2.6, mode.display_name(), label_col);
        hud.push_text(
            x + 26.0,
            y + 40.0,
            1.5,
            descriptions[idx],
            [0.62, 0.72, 0.82, 1.0],
        );
        let num = format!("[{}]", idx + 1);
        hud.push_text(
            x + row_w - 20.0 - text_width(&num, 1.9),
            y + 22.0,
            1.9,
            &num,
            if selected { NEON_AMBER } else { MUTED_TEXT },
        );
    }

    // Right-hand panel: the selected mode's rule summary.
    let panel_x = x + row_w + 48.0;
    if panel_x + 220.0 < w {
        let mode = menu.selected_single_mode();
        hud.push_rect(
            panel_x,
            list_y,
            300.0,
            2.0 * (row_h + gap) - gap,
            [0.03, 0.05, 0.08, 0.80],
        );
        hud.push_text(
            panel_x + 20.0,
            list_y + 18.0,
            2.0,
            mode.label(),
            NEON_MAGENTA,
        );
        let lines: [&str; 4] = match mode {
            GameMode::Hunt => [
                "TARGETS 3 HIGH VALUE BOTS",
                "LIVES    ONE - NO RESPAWN",
                "CLOCK    8 MINUTES",
                "PRESS F5 TO RESTART",
            ],
            _ => [
                "FORMAT   5 V 5 BOMB",
                "SITES    A / B PLANT",
                "ROUNDS   90 SECOND TIMER",
                "BUY MENU [B] IN SPAWN",
            ],
        };
        for (i, line) in lines.iter().enumerate() {
            hud.push_text(
                panel_x + 20.0,
                list_y + 54.0 + i as f32 * 26.0,
                1.5,
                line,
                MUTED_TEXT,
            );
        }
        hud.push_rect(
            panel_x + 20.0,
            list_y + 176.0,
            260.0,
            2.0,
            [0.10, 0.18, 0.24, 1.0],
        );
        hud.push_text(
            panel_x + 20.0,
            list_y + 196.0,
            1.5,
            "PRESS ENTER TO DEPLOY",
            [0.55, 0.95, 0.72, 1.0],
        );
    }
}

fn draw_settings_page(
    hud: &mut Hud2d,
    size: (u32, u32),
    menu: &SplashMenu,
    settings: &SettingsValues,
    x: f32,
) {
    let w = size.0 as f32;
    let h = size.1 as f32;
    let row_w = 760.0_f32.min(w - x * 2.0).max(420.0);
    let row_h = 52.0;
    let gap = 10.0;
    let list_y = (h * 0.32).max(200.0);

    hud.push_text(x, list_y - 38.0, 2.3, "SETTINGS", NEON_AMBER);
    let sub_x = x + text_width("SETTINGS", 2.3) + 18.0;
    hud.push_text(
        sub_x,
        list_y - 34.0,
        1.5,
        "APPLIED LIVE TO THE RENDERER",
        MUTED_TEXT,
    );

    for (idx, item) in SettingsItem::ALL.iter().enumerate() {
        let y = list_y + idx as f32 * (row_h + gap);
        let selected = idx == menu.settings_index();
        let bg = if selected {
            [0.06, 0.20, 0.17, 0.96]
        } else {
            [0.035, 0.055, 0.085, 0.86]
        };
        hud.push_rect(x, y, row_w, row_h, bg);
        hud.push_rect(
            x,
            y,
            row_w,
            2.0,
            if selected {
                NEON_TEAL
            } else {
                [0.10, 0.16, 0.22, 0.9]
            },
        );
        if selected {
            hud.push_rect(x, y, 6.0, row_h, NEON_TEAL);
        }
        let label_col = if selected {
            [0.85, 1.0, 0.92, 1.0]
        } else {
            [0.80, 0.86, 0.94, 1.0]
        };
        hud.push_text(x + 26.0, y + 15.0, 2.2, item.label(), label_col);

        let value = settings.value_text(*item);
        let value_scale = 2.4;
        let value_x = x + row_w - 30.0 - text_width(&value, value_scale);
        let value_col = if selected {
            NEON_AMBER
        } else {
            [0.70, 0.80, 0.90, 1.0]
        };
        hud.push_text(value_x, y + 13.0, value_scale, &value, value_col);

        if selected {
            hud.push_text(value_x - 26.0, y + 18.0, 2.0, "-", NEON_TEAL);
            hud.push_text(x + row_w - 18.0, y + 18.0, 2.0, "+", NEON_TEAL);
        }
    }

    let hint_y = list_y + SettingsItem::ALL.len() as f32 * (row_h + gap) + 4.0;
    hud.push_rect(x, hint_y, row_w, 34.0, [0.03, 0.05, 0.08, 0.88]);
    hud.push_rect(x, hint_y, 3.0, 34.0, NEON_AMBER);
    hud.push_text(
        x + 16.0,
        hint_y + 11.0,
        1.7,
        menu.selected_setting().hint(),
        [0.90, 0.94, 1.0, 1.0],
    );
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
}

pub struct ModeHudState<'a> {
    pub mode: GameMode,
    pub hunt: Option<&'a HuntState>,
    pub gunrace: Option<&'a GunRaceState>,
    pub siege: Option<&'a CoopSiegeState>,
}

#[allow(clippy::too_many_arguments)]
pub fn build_hud(
    hud: &mut Hud2d,
    size: (u32, u32),
    player: &LocalPlayer,
    bots: &[Bot],
    match_state: &MatchState,
    explosives: &ExplosivesSystem,
    time_of_day: f32,
    snow_intensity: f32,
    fxaa_on: bool,
    cursor_locked: bool,
    mode: &ModeHudState<'_>,
    lobby: &LobbyHudState<'_>,
    raid: Option<&RaidState>,
    stash_credits: i32,
    acoustic_label: &str,
) {
    hud.clear();
    let w = size.0 as f32;
    let h = size.1 as f32;
    let cx = w * 0.5;
    let cy = h * 0.5;

    // The lobby is a modal overlay: skip the busy in-game HUD so its many text
    // quads do not exhaust the fixed HUD vertex buffer before the 6th card.
    if lobby.open {
        hud.push_rect(0.0, 0.0, w, h, [0.02, 0.03, 0.05, 0.45]);
        push_lobby_overlay(hud, size, lobby);
        return;
    }

    // 1. Dynamic CS Crosshair (or AWP Scope overlay)
    if player.scoped {
        hud.push_rect(0.0, cy - 1.0, w, 2.0, [0.05, 0.05, 0.05, 0.9]);
        hud.push_rect(cx - 1.0, 0.0, 2.0, h, [0.05, 0.05, 0.05, 0.9]);
        hud.push_rect(cx - 3.0, cy - 3.0, 6.0, 6.0, [1.0, 0.15, 0.15, 0.95]);
    } else {
        let speed = Vec3::new(player.controller.vel.x, 0.0, player.controller.vel.z).length();
        let spread_px = 5.0 + speed * 2.2 + player.recoil_pitch * 260.0;
        let len = 8.0;
        let col = [0.2, 1.0, 0.35, 0.92];
        hud.push_rect(cx - spread_px - len, cy - 1.0, len, 2.0, col);
        hud.push_rect(cx + spread_px, cy - 1.0, len, 2.0, col);
        hud.push_rect(cx - 1.0, cy - spread_px - len, 2.0, len, col);
        hud.push_rect(cx - 1.0, cy + spread_px, 2.0, len, col);
    }

    // 2. Hitmarker Feedback (White body, Crimson/Gold double-tick headshot, Kill flash)
    if let Some(hm) = player.hitmarker {
        let alpha = (hm.timer / 0.24).clamp(0.0, 1.0);
        let col = if hm.killed || hm.headshot {
            [1.0, 0.18, 0.15, alpha]
        } else if hm.armored {
            [0.65, 0.85, 1.0, alpha]
        } else {
            [1.0, 1.0, 1.0, alpha]
        };
        let d0 = 6.0;
        let d1 = if hm.headshot { 16.0 } else { 13.0 };
        let thick = if hm.killed { 3.2 } else { 2.2 };
        hud.push_line(cx - d0, cy - d0, cx - d1, cy - d1, thick, col);
        hud.push_line(cx + d0, cy - d0, cx + d1, cy - d1, thick, col);
        hud.push_line(cx - d0, cy + d0, cx - d1, cy + d1, thick, col);
        hud.push_line(cx + d0, cy + d0, cx + d1, cy + d1, thick, col);
        if hm.headshot {
            hud.push_text(
                cx - 42.0,
                cy + 26.0,
                2.0,
                if hm.killed { "HEADSHOT!" } else { "DINK!" },
                col,
            );
        } else if hm.killed {
            hud.push_text(cx - 24.0, cy + 26.0, 2.0, "KILL", col);
        }
    }

    // 3. Directional Incoming Damage Arcs
    let fwd = player.forward();
    let right = player.right();
    for dmg in &player.damage_arcs {
        let to_src = (dmg.source_pos - player.controller.pos).normalize_or_zero();
        let angle = to_src.dot(right).atan2(to_src.dot(fwd));
        let r = 82.0;
        let px = cx + angle.sin() * r;
        let py = cy - angle.cos() * r;
        let a = (dmg.timer / 1.4).clamp(0.0, 1.0);
        hud.push_rect(px - 10.0, py - 10.0, 20.0, 20.0, [1.0, 0.1, 0.1, a * 0.85]);
    }

    // 4. Top Match Bar (mode-specific clock vs Deathmatch vs CT/T rounds)
    let secs = match_state.timer.max(0.0) as u32;
    if let Some(raid) = raid {
        let secs = raid.time_left.max(0.0) as u32;
        hud.push_rect(cx - 170.0, 12.0, 340.0, 38.0, [0.05, 0.07, 0.10, 0.80]);
        hud.push_text(
            cx - 156.0,
            22.0,
            2.2,
            &format!("RAID {:02}:{:02}", secs / 60, secs % 60),
            [1.0, 0.82, 0.30, 1.0],
        );
        hud.push_text(
            cx + 18.0,
            22.0,
            1.9,
            &format!("LOOT ${}", raid.carried_value()),
            [0.45, 1.0, 0.70, 1.0],
        );
    } else if let Some(hunt) = mode.hunt {
        let secs = hunt.time_left.max(0.0) as u32;
        hud.push_rect(cx - 150.0, 12.0, 300.0, 38.0, [0.05, 0.07, 0.10, 0.78]);
        hud.push_text(
            cx - 136.0,
            22.0,
            2.3,
            &format!("HUNT {:02}:{:02}", secs / 60, secs % 60),
            [1.0, 0.82, 0.30, 1.0],
        );
        hud.push_text(
            cx + 22.0,
            22.0,
            2.1,
            &format!("TARGET {}/{}", hunt.stage_number(), HUNT_TARGET_COUNT),
            [1.0, 1.0, 1.0, 1.0],
        );
    } else if let Some(race) = mode.gunrace {
        let secs = race.time_left.max(0.0) as u32;
        hud.push_rect(cx - 170.0, 12.0, 340.0, 38.0, [0.05, 0.07, 0.10, 0.78]);
        hud.push_text(
            cx - 156.0,
            22.0,
            2.2,
            &format!("GUNRACE {:02}:{:02}", secs / 60, secs % 60),
            [0.55, 0.90, 1.0, 1.0],
        );
        let leader = race
            .leader()
            .map(|id| format!("LEAD P{id}"))
            .unwrap_or_else(|| String::from("NO PLAYERS"));
        hud.push_text(cx + 28.0, 22.0, 2.0, &leader, [1.0, 1.0, 1.0, 1.0]);
    } else if let Some(siege) = mode.siege {
        hud.push_rect(cx - 180.0, 12.0, 360.0, 38.0, [0.05, 0.07, 0.10, 0.78]);
        hud.push_text(
            cx - 166.0,
            22.0,
            2.2,
            &format!("SIEGE W{}/{}", siege.wave, SIEGE_WAVES),
            [1.0, 0.65, 0.35, 1.0],
        );
        let status = if siege.phase == SiegePhase::Preparing {
            format!("BUY/REPAIR {:.0}s", siege.phase_timer)
        } else {
            format!("{} BOTS LEFT", siege.bots_remaining)
        };
        hud.push_text(cx + 22.0, 22.0, 1.9, &status, [1.0, 1.0, 1.0, 1.0]);
    } else if lobby.connected {
        let mode_label = lobby.mode.map(|m| m.label.as_str()).unwrap_or("DEATHMATCH");
        hud.push_rect(cx - 150.0, 12.0, 300.0, 38.0, [0.05, 0.07, 0.10, 0.78]);
        hud.push_text(cx - 136.0, 22.0, 1.8, mode_label, [0.45, 0.95, 0.72, 1.0]);
        hud.push_text(
            cx - 18.0,
            22.0,
            2.2,
            &format!("{:02}:{:02}", secs / 60, secs % 60),
            [1.0, 1.0, 1.0, 1.0],
        );
        hud.push_text(
            cx + 48.0,
            23.0,
            1.8,
            &format!("K:{} D:{}", player.kills, player.deaths),
            [1.0, 1.0, 1.0, 1.0],
        );
    } else {
        hud.push_rect(cx - 110.0, 12.0, 220.0, 38.0, [0.05, 0.07, 0.10, 0.72]);
        hud.push_text(
            cx - 96.0,
            22.0,
            2.5,
            &format!("CT {}", match_state.ct_score),
            [0.4, 0.75, 1.0, 1.0],
        );
        hud.push_text(
            cx - 26.0,
            22.0,
            2.5,
            &format!("{:02}:{:02}", secs / 60, secs % 60),
            [1.0, 1.0, 1.0, 1.0],
        );
        hud.push_text(
            cx + 46.0,
            22.0,
            2.5,
            &format!("T {}", match_state.t_score),
            [1.0, 0.45, 0.3, 1.0],
        );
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
                hud.push_rect(cx - 168.0, 54.0, 336.0, 24.0, [0.05, 0.07, 0.11, 0.80]);
                hud.push_text(cx - 158.0, 60.0, 1.7, &line, col);
            }
        }
    }

    if let Some(c4) = &explosives.planted_c4 {
        hud.push_rect(cx - 88.0, 86.0, 176.0, 26.0, [0.55, 0.08, 0.08, 0.85]);
        hud.push_text(
            cx - 72.0,
            92.0,
            2.2,
            &format!("C4 ARMED {:.1}", c4.timer),
            [1.0, 0.9, 0.2, 1.0],
        );
    }

    // HUNT target health / intermission bar, or COOP SIEGE shared core bar.
    if let Some(hunt) = mode.hunt {
        if let Some(kind) = hunt.current_target() {
            let frac = (hunt.target_hp / hunt.target_max_hp.max(1.0)).clamp(0.0, 1.0);
            hud.push_rect(cx - 150.0, 56.0, 300.0, 34.0, [0.07, 0.05, 0.05, 0.80]);
            hud.push_text(
                cx - 140.0,
                61.0,
                1.7,
                &format!(
                    "{}  {:.0}/{:.0}",
                    kind.display_name(),
                    hunt.target_hp,
                    hunt.target_max_hp
                ),
                [1.0, 0.72, 0.42, 1.0],
            );
            hud.push_rect(cx - 140.0, 80.0, 280.0, 5.0, [0.16, 0.10, 0.10, 0.95]);
            hud.push_rect(cx - 140.0, 80.0, 280.0 * frac, 5.0, [0.95, 0.24, 0.18, 1.0]);
        } else if hunt.phase == HuntPhase::TargetDown {
            hud.push_rect(cx - 150.0, 56.0, 300.0, 28.0, [0.07, 0.08, 0.10, 0.82]);
            hud.push_text(
                cx - 138.0,
                62.0,
                1.8,
                &format!("NEXT TARGET IN {:.1}s", hunt.stage_break),
                [1.0, 0.88, 0.40, 1.0],
            );
        }
    } else if let Some(siege) = mode.siege {
        let frac = (siege.core_hp / SIEGE_CORE_MAX_HP).clamp(0.0, 1.0);
        hud.push_rect(cx - 170.0, 56.0, 340.0, 34.0, [0.05, 0.07, 0.10, 0.80]);
        hud.push_text(
            cx - 160.0,
            61.0,
            1.7,
            &format!(
                "CORE {:.0}/{:.0}  DOWNED {}",
                siege.core_hp,
                SIEGE_CORE_MAX_HP,
                siege.downed_count()
            ),
            [0.55, 0.90, 1.0, 1.0],
        );
        hud.push_rect(cx - 160.0, 80.0, 320.0, 5.0, [0.10, 0.12, 0.16, 0.95]);
        hud.push_rect(cx - 160.0, 80.0, 320.0 * frac, 5.0, [0.25, 0.75, 1.0, 1.0]);
    }

    if match_state.phase == RoundPhase::RoundEnd
        || (lobby.connected && player.hp <= 0.0 && !match_state.status_banner.is_empty())
    {
        hud.push_rect(
            cx - 190.0,
            cy - 110.0,
            380.0,
            42.0,
            [0.05, 0.07, 0.10, 0.82],
        );
        hud.push_text(
            cx - 165.0,
            cy - 98.0,
            2.5,
            &match_state.status_banner,
            [1.0, 0.9, 0.3, 1.0],
        );
    }

    // 5. Mini-Radar (Top-Left)
    let r_size = 136.0;
    let rx = 18.0;
    let ry = 18.0;
    hud.push_rect(rx, ry, r_size, r_size, [0.04, 0.06, 0.09, 0.75]);
    hud.push_rect(
        rx + r_size * 0.5 - 3.0,
        ry + r_size * 0.5 - 3.0,
        6.0,
        6.0,
        [0.2, 1.0, 0.4, 1.0],
    );
    if lobby.connected {
        for rp in lobby.remotes.values() {
            if rp.hp <= 0.0 {
                continue;
            }
            let rel = (rp.pos - player.controller.pos) * 2.1;
            let bx = (rx + r_size * 0.5 + rel.x).clamp(rx + 4.0, rx + r_size - 6.0);
            let by = (ry + r_size * 0.5 + rel.z).clamp(ry + 4.0, ry + r_size - 6.0);
            hud.push_rect(bx - 2.5, by - 2.5, 5.0, 5.0, [1.0, 0.35, 0.25, 0.95]);
        }
    } else {
        for bot in bots {
            if !bot.alive {
                continue;
            }
            let rel = (bot.pos - player.controller.pos) * 2.1;
            let bx = (rx + r_size * 0.5 + rel.x).clamp(rx + 4.0, rx + r_size - 6.0);
            let by = (ry + r_size * 0.5 + rel.z).clamp(ry + 4.0, ry + r_size - 6.0);
            hud.push_rect(bx - 2.5, by - 2.5, 5.0, 5.0, [1.0, 0.25, 0.2, 0.95]);
        }
    }
    hud.push_text(
        rx + 6.0,
        ry + r_size + 6.0,
        1.8,
        &match_state.map_name,
        [0.8, 0.9, 1.0, 0.9],
    );

    // v0.2.1 raid: clock, carried loot, stash and rotating extraction state.
    if let Some(raid) = raid {
        let px = 14.0;
        let py = 186.0;
        hud.push_rect(px, py, 304.0, 108.0, [0.05, 0.06, 0.09, 0.80]);
        hud.push_text(px + 10.0, py + 7.0, 1.6, "RAID", NEON_AMBER);
        hud.push_text(
            px + 10.0,
            py + 26.0,
            1.4,
            &raid.status_line(),
            [1.0, 0.88, 0.55, 1.0],
        );
        hud.push_text(
            px + 10.0,
            py + 44.0,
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
        hud.push_text(
            px + 10.0,
            py + 62.0,
            1.3,
            &ex_line,
            if ex.is_open() {
                [0.35, 1.0, 0.65, 1.0]
            } else {
                MUTED_TEXT
            },
        );
        let searched = raid.containers.iter().filter(|c| c.searched).count();
        hud.push_text(
            px + 10.0,
            py + 80.0,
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
        hud.push_text(
            px + 10.0,
            py + 94.0,
            1.2,
            &format!("ACOUSTICS: {acoustic_label}"),
            [0.55, 0.85, 1.0, 1.0],
        );
    } else {
        hud.push_text(
            20.0,
            156.0,
            1.3,
            &format!("ACOUSTICS: {acoustic_label}"),
            [0.55, 0.85, 1.0, 0.9],
        );
    }

    // Extraction hold progress.
    if let Some(raid) = raid {
        if raid.phase == RaidPhase::Infil && raid.extraction.progress > 0.01 {
            let frac = raid.extraction.progress.clamp(0.0, 1.0);
            hud.push_rect(cx - 130.0, h - 148.0, 260.0, 26.0, [0.04, 0.08, 0.06, 0.85]);
            hud.push_rect(cx - 120.0, h - 136.0, 240.0, 6.0, [0.10, 0.16, 0.12, 1.0]);
            hud.push_rect(cx - 120.0, h - 136.0, 240.0 * frac, 6.0, NEON_TEAL);
            hud.push_text(
                cx - 118.0,
                h - 128.0,
                1.4,
                "EXTRACTING",
                [0.55, 1.0, 0.72, 1.0],
            );
        }
    }

    // 6. Engine Telemetry & Controls (Top-Right)
    let env_txt = format!(
        "TOD {:02.0}:00  PRECIP {:.0}%  FXAA {}",
        time_of_day,
        snow_intensity * 100.0,
        if fxaa_on { "ON" } else { "OFF" }
    );
    hud.push_rect(w - 310.0, 16.0, 294.0, 44.0, [0.04, 0.06, 0.09, 0.65]);
    hud.push_text(w - 300.0, 22.0, 1.7, &env_txt, [0.75, 0.92, 1.0, 0.95]);
    let controls = if mode.hunt.is_some() {
        "[V]CAM [B]BUY [ALT+T]MAG [5][6]MED [F5]RETRY"
    } else if mode.gunrace.is_some() || mode.siege.is_some() {
        "[V]CAM [F1]SKY [F2]PRECIP [M]LOBBY"
    } else {
        "[V]CAM [ALT+T]MAG [5][6]MED [B]MODE/BUY"
    };
    hud.push_text(w - 300.0, 40.0, 1.45, controls, [0.7, 0.75, 0.82, 0.9]);

    // Killfeed below telemetry
    for (idx, (msg, ttl)) in match_state.killfeed.iter().enumerate() {
        let a = (*ttl).min(1.0);
        hud.push_rect(
            w - 280.0,
            70.0 + idx as f32 * 24.0,
            264.0,
            20.0,
            [0.05, 0.05, 0.08, a * 0.65],
        );
        hud.push_text(
            w - 272.0,
            74.0 + idx as f32 * 24.0,
            1.6,
            msg,
            [1.0, 0.88, 0.6, a],
        );
    }

    // 7. Bottom-Left HP, Armor, Money
    hud.push_rect(18.0, h - 72.0, 270.0, 54.0, [0.04, 0.06, 0.09, 0.78]);
    hud.push_text(
        30.0,
        h - 56.0,
        3.0,
        &format!("HP {:3.0}", player.hp),
        [0.3, 1.0, 0.5, 1.0],
    );
    hud.push_text(
        155.0,
        h - 56.0,
        2.5,
        &format!("AR {:3.0}", player.armor),
        [0.45, 0.8, 1.0, 1.0],
    );
    hud.push_text(
        30.0,
        h - 98.0,
        2.5,
        &format!(
            "{}${}",
            if mode.hunt.is_some() { "BOUNTY " } else { "" },
            player.money
        ),
        [0.45, 0.95, 0.4, 1.0],
    );

    // v0.2.1 localized body health + medical status panel.
    let bp_x = 300.0;
    let bp_y = h - 158.0;
    hud.push_rect(bp_x, bp_y, 250.0, 140.0, [0.04, 0.06, 0.09, 0.78]);
    hud.push_text(bp_x + 10.0, bp_y + 7.0, 1.5, "BODY", MUTED_TEXT);
    let rows = player.body.hud_rows();
    let row_labels = ["HEAD", "THORAX", "STOMACH", "ARMS", "LEGS"];
    for (i, label) in row_labels.iter().enumerate() {
        let y = bp_y + 25.0 + i as f32 * 16.0;
        let frac = rows[i].clamp(0.0, 1.0);
        let col = if frac > 0.6 {
            [0.30, 1.0, 0.52, 1.0]
        } else if frac > 0.3 {
            NEON_AMBER
        } else {
            [1.0, 0.25, 0.20, 1.0]
        };
        hud.push_text(bp_x + 10.0, y, 1.25, label, MUTED_TEXT);
        hud.push_rect(bp_x + 72.0, y + 2.0, 118.0, 8.0, [0.11, 0.13, 0.17, 1.0]);
        hud.push_rect(bp_x + 72.0, y + 2.0, 118.0 * frac, 8.0, col);
        hud.push_text(bp_x + 196.0, y, 1.15, &format!("{:.0}", frac * 100.0), col);
    }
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
    hud.push_text(
        bp_x + 10.0,
        bp_y + 112.0,
        1.2,
        &status_line,
        if status.is_empty() {
            [0.55, 0.95, 0.72, 1.0]
        } else {
            [1.0, 0.42, 0.32, 1.0]
        },
    );
    hud.push_text(
        bp_x + 10.0,
        bp_y + 126.0,
        1.2,
        &format!(
            "[5] BANDAGE {}   [6] SPLINT {}   ARMOR {:.0}%",
            player.bandages,
            player.splints,
            player.armor_durability * 100.0
        ),
        [0.80, 0.86, 0.95, 1.0],
    );

    // 8. Bottom-Right Weapon, ammo, fire mode, heat, jam and reload stages
    hud.push_rect(w - 262.0, h - 118.0, 244.0, 100.0, [0.04, 0.06, 0.09, 0.78]);
    if let Some(weap) = player.active_weapon() {
        let spec = weap.kind.spec();
        hud.push_text(w - 248.0, h - 108.0, 2.0, spec.name, [0.95, 0.9, 0.65, 1.0]);
        hud.push_text(
            w - 120.0,
            h - 106.0,
            1.6,
            weap.fire_mode.label(),
            [0.55, 0.9, 1.0, 1.0],
        );
        if weap.jammed {
            hud.push_text(
                w - 248.0,
                h - 84.0,
                2.2,
                if weap.jam_timer > 0.0 {
                    "CLEARING JAM..."
                } else {
                    "JAMMED - PRESS [R]"
                },
                [1.0, 0.35, 0.25, 1.0],
            );
        } else if weap.is_reloading() {
            hud.push_text(
                w - 248.0,
                h - 84.0,
                1.9,
                &format!("RELOAD {}", weap.reload_stage_label()),
                [1.0, 0.6, 0.25, 1.0],
            );
            hud.push_rect(w - 248.0, h - 68.0, 200.0, 5.0, [0.14, 0.11, 0.08, 1.0]);
            hud.push_rect(
                w - 248.0,
                h - 68.0,
                200.0 * weap.reload_progress(),
                5.0,
                [1.0, 0.6, 0.25, 1.0],
            );
        } else if spec.mag_size > 0 {
            hud.push_text(
                w - 248.0,
                h - 86.0,
                2.5,
                &format!("{}/{}", weap.ammo_in_mag, weap.reserve),
                [1.0, 1.0, 1.0, 1.0],
            );
        }
        let heat = weap.heat_ratio();
        hud.push_rect(w - 248.0, h - 58.0, 200.0, 5.0, [0.12, 0.13, 0.17, 1.0]);
        hud.push_rect(
            w - 248.0,
            h - 58.0,
            200.0 * heat,
            5.0,
            if heat > 0.75 {
                [1.0, 0.25, 0.2, 1.0]
            } else if heat > 0.4 {
                NEON_AMBER
            } else {
                [0.45, 0.85, 1.0, 1.0]
            },
        );
        let mods = if weap.mods.suppressor { "SUP " } else { "" };
        let ap = if weap.mods.ap_rounds { "AP " } else { "" };
        hud.push_text(
            w - 248.0,
            h - 46.0,
            1.2,
            &format!("HEAT {:.0}%  {mods}{ap}[B]MODE", heat * 100.0),
            [0.78, 0.84, 0.94, 1.0],
        );
        if weap.mag_inspect > 0.0 {
            hud.push_text(
                w - 248.0,
                h - 30.0,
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

    // 9. Buy Menu Overlay [B]
    if match_state.buy_menu_open {
        hud.push_rect(
            cx - 210.0,
            cy - 165.0,
            420.0,
            325.0,
            [0.05, 0.08, 0.12, 0.90],
        );
        hud.push_text(
            cx - 190.0,
            cy - 148.0,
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
            hud.push_text(
                cx - 180.0,
                cy - 106.0 + i as f32 * 28.0,
                2.0,
                line,
                [0.9, 0.95, 1.0, 1.0],
            );
        }
    } else if !cursor_locked && !lobby.open {
        hud.push_rect(cx - 170.0, cy + 48.0, 340.0, 34.0, [0.05, 0.07, 0.10, 0.85]);
        hud.push_text(
            cx - 150.0,
            cy + 56.0,
            2.0,
            "CLICK WINDOW TO LOCK MOUSE",
            [1.0, 0.9, 0.4, 1.0],
        );
    }
    if player.bullet_time_blend > 0.05 {
        let a = player.bullet_time_blend.clamp(0.0, 1.0);
        hud.push_rect(cx - 118.0, 44.0, 236.0, 22.0, [0.18, 0.04, 0.03, 0.82 * a]);
        hud.push_text(
            cx - 102.0,
            49.0,
            1.7,
            "BULLET TIME  0.1x [TAB]",
            [1.0, 0.55, 0.25, a],
        );
    }

    // 10. Multiplayer HUD Badge & Remote Player Nametags
    if lobby.connected {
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
        hud.push_rect(
            14.0,
            166.0,
            (badge.len() as f32 * 8.4 + 16.0).max(210.0),
            22.0,
            [0.05, 0.11, 0.16, 0.82],
        );
        hud.push_text(22.0, 171.0, 1.6, &badge, [0.45, 0.95, 0.72, 1.0]);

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
                    let tw = tag.len() as f32 * 7.8 + 12.0;
                    hud.push_rect(sx - tw * 0.5, sy - 18.0, tw, 18.0, [0.04, 0.06, 0.10, 0.78]);
                    hud.push_text(
                        sx - tw * 0.5 + 6.0,
                        sy - 14.0,
                        1.5,
                        &tag,
                        [0.85, 0.95, 1.0, 1.0],
                    );
                }
            }
        }
    } else if mode.hunt.is_some() {
        hud.push_rect(14.0, 166.0, 250.0, 22.0, [0.08, 0.06, 0.05, 0.82]);
        hud.push_text(
            22.0,
            171.0,
            1.6,
            "HUNT - ONE LIFE PVE CONTRACT",
            [1.0, 0.78, 0.42, 0.95],
        );
    } else if mode.gunrace.is_some() || mode.siege.is_some() {
        hud.push_rect(14.0, 166.0, 250.0, 22.0, [0.05, 0.08, 0.12, 0.82]);
        hud.push_text(
            22.0,
            171.0,
            1.6,
            &format!("{} - SFU ROOM MODE", mode.mode.display_name()),
            [0.55, 0.90, 1.0, 0.95],
        );
    } else {
        hud.push_rect(14.0, 166.0, 210.0, 22.0, [0.05, 0.07, 0.11, 0.72]);
        hud.push_text(
            22.0,
            171.0,
            1.6,
            "[M] MULTIPLAYER LOBBY",
            [0.75, 0.85, 0.98, 0.95],
        );
    }
}

fn push_lobby_overlay(hud: &mut Hud2d, size: (u32, u32), lobby: &LobbyHudState<'_>) {
    let w = size.0 as f32;
    let h = size.1 as f32;
    let cx = w * 0.5;
    let cy = h * 0.5;
    let bw = 520.0;
    let bh = 380.0;
    let bx = cx - bw * 0.5;
    let by = cy - bh * 0.5;
    hud.push_rect(bx, by, bw, bh, [0.04, 0.06, 0.10, 0.94]);
    hud.push_text(
        bx + 24.0,
        by + 20.0,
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
    hud.push_text(
        bx + 24.0,
        by + 64.0,
        1.8,
        "USERNAME (REQUIRED):",
        [0.80, 0.88, 0.96, 1.0],
    );
    hud.push_rect(bx + 24.0, by + 88.0, 240.0, 32.0, u_bg);
    let u_disp = if !lobby.focus_code {
        format!("{}_", lobby.username)
    } else {
        lobby.username.to_string()
    };
    hud.push_text(bx + 34.0, by + 96.0, 2.0, &u_disp, [1.0, 1.0, 1.0, 1.0]);

    // 4-Digit Lobby ID field
    let c_bg = if lobby.focus_code {
        [0.12, 0.20, 0.30, 0.95]
    } else {
        [0.08, 0.11, 0.16, 0.90]
    };
    hud.push_text(
        bx + 290.0,
        by + 64.0,
        1.8,
        "4-DIGIT LOBBY ID:",
        [0.80, 0.88, 0.96, 1.0],
    );
    hud.push_rect(bx + 290.0, by + 88.0, 190.0, 32.0, c_bg);
    let c_disp = if lobby.focus_code {
        format!("{}_", lobby.lobby_code)
    } else {
        lobby.lobby_code.to_string()
    };
    hud.push_text(bx + 300.0, by + 96.0, 2.0, &c_disp, [0.45, 0.95, 0.72, 1.0]);
    hud.push_text(
        bx + 24.0,
        by + 130.0,
        1.5,
        "[TAB] SWITCH FIELD   [BACKSPACE] DELETE",
        [0.60, 0.70, 0.82, 1.0],
    );

    // Character Select (Required)
    hud.push_text(
        bx + 24.0,
        by + 168.0,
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
    ];
    for (idx, (label, ch)) in chars.iter().enumerate() {
        let selected = lobby.selected_char == Some(*ch);
        let card_x = bx + 24.0 + (idx % 3) as f32 * 160.0;
        let card_y = by + 194.0 + (idx / 3) as f32 * 46.0;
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
        hud.push_rect(card_x, card_y, 148.0, 40.0, card_col);
        hud.push_text(card_x + 14.0, card_y + 13.0, 2.0, label, txt_col);
    }

    // Mode selection (room mode is fixed on first join)
    hud.push_text(bx + 24.0, by + 300.0, 1.5, "MODE:", [0.80, 0.88, 0.96, 1.0]);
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
        hud.push_text(
            bx + 82.0 + idx as f32 * 142.0,
            by + 300.0,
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
    hud.push_text(
        bx + 24.0,
        by + 318.0,
        1.35,
        if lobby.lobby_raid {
            "[F7] RAID SELECTED (1-4 CO-OP, 25 MIN, EXTRACT)"
        } else {
            "[F7] RAID (1-4 CO-OP, 25 MIN, EXTRACT)"
        },
        raid_col,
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
        "ENTER USERNAME, 4-DIGIT ID, AND PICK [1]-[6] CHARACTER".to_string()
    };
    let act_col = if ready || lobby.connected {
        [0.45, 0.95, 0.65, 1.0]
    } else {
        [1.0, 0.65, 0.35, 1.0]
    };
    hud.push_text(bx + 24.0, by + 334.0, 1.8, &action_line, act_col);
    if !lobby.status.is_empty() {
        hud.push_text(
            bx + 24.0,
            by + 362.0,
            1.6,
            lobby.status,
            [0.85, 0.90, 0.98, 1.0],
        );
    }
}
