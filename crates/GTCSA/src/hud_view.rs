use std::collections::HashMap;
use glam::{Mat4, Vec3, Vec4};
use engine_render::Hud2d;
use crate::bots::Bot;
use crate::explosives::ExplosivesSystem;
use crate::menu::{SettingsItem, SettingsValues, SplashItem, SplashMenu, SplashScreen};
use crate::net_client::CharacterChoice;
use crate::player::LocalPlayer;
use crate::remote_players::RemotePlayer;
use crate::state::{MatchState, RoundPhase};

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
    hud.push_text(x + 6.0, 132.0, 2.2, "CYBERPUNK HONG KONG TACTICAL SHOOTER", NEON_TEAL);
    hud.push_text(x + 6.0, 160.0, 1.6, "CS3 ENGINE - RUST + WGPU - 128 HZ FIXED STEP", MUTED_TEXT);

    match menu.screen() {
        SplashScreen::Main => draw_splash_main(hud, size, menu, x),
        SplashScreen::Settings => draw_settings_page(hud, size, menu, settings, x),
    }

    hud.push_rect(0.0, h - 42.0, w, 42.0, [0.03, 0.05, 0.08, 0.92]);
    let footer = match menu.screen() {
        SplashScreen::Main => "UP/DOWN SELECT   ENTER CONFIRM   ESC QUIT",
        SplashScreen::Settings => "UP/DOWN SELECT   LEFT/RIGHT ADJUST   [R] RESET   ENTER/ESC BACK",
    };
    hud.push_text(x, h - 27.0, 1.6, footer, [0.55, 0.66, 0.78, 1.0]);
    let ver = "GTCSA 0.1.0 - CS3";
    hud.push_text(w - x - text_width(ver, 1.4), h - 25.0, 1.4, ver, [0.45, 0.55, 0.66, 1.0]);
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
        let bg = if selected { [0.06, 0.20, 0.17, 0.96] } else { [0.035, 0.055, 0.085, 0.86] };
        hud.push_rect(x, y, row_w, row_h, bg);
        hud.push_rect(x, y, row_w, 2.0, if selected { NEON_TEAL } else { [0.10, 0.16, 0.22, 0.9] });
        if selected {
            hud.push_rect(x, y, 6.0, row_h, NEON_TEAL);
        }
        let label_col = if selected { [0.85, 1.0, 0.92, 1.0] } else { [0.80, 0.86, 0.94, 1.0] };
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
        hud.push_rect(panel_x, list_y, 300.0, 3.0 * (row_h + gap) - gap, [0.03, 0.05, 0.08, 0.80]);
        hud.push_text(panel_x + 20.0, list_y + 18.0, 2.0, "SESSION", NEON_MAGENTA);
        let lines = [
            "MODE  OFFLINE OR ONLINE",
            "MAP   HK CYBERPUNK",
            "TICK  128 HZ SIMULATION",
            "INPUT 3RD PERSON TACTICAL",
        ];
        for (i, line) in lines.iter().enumerate() {
            hud.push_text(panel_x + 20.0, list_y + 54.0 + i as f32 * 26.0, 1.5, line, MUTED_TEXT);
        }
        hud.push_rect(panel_x + 20.0, list_y + 180.0, 260.0, 2.0, [0.10, 0.18, 0.24, 1.0]);
        hud.push_text(panel_x + 20.0, list_y + 200.0, 1.5, "SELECT A MODE TO BEGIN", [0.55, 0.95, 0.72, 1.0]);
    }
}

fn draw_settings_page(hud: &mut Hud2d, size: (u32, u32), menu: &SplashMenu, settings: &SettingsValues, x: f32) {
    let w = size.0 as f32;
    let h = size.1 as f32;
    let row_w = 760.0_f32.min(w - x * 2.0).max(420.0);
    let row_h = 52.0;
    let gap = 10.0;
    let list_y = (h * 0.32).max(200.0);

    hud.push_text(x, list_y - 38.0, 2.3, "SETTINGS", NEON_AMBER);
    let sub_x = x + text_width("SETTINGS", 2.3) + 18.0;
    hud.push_text(sub_x, list_y - 34.0, 1.5, "APPLIED LIVE TO THE RENDERER", MUTED_TEXT);

    for (idx, item) in SettingsItem::ALL.iter().enumerate() {
        let y = list_y + idx as f32 * (row_h + gap);
        let selected = idx == menu.settings_index();
        let bg = if selected { [0.06, 0.20, 0.17, 0.96] } else { [0.035, 0.055, 0.085, 0.86] };
        hud.push_rect(x, y, row_w, row_h, bg);
        hud.push_rect(x, y, row_w, 2.0, if selected { NEON_TEAL } else { [0.10, 0.16, 0.22, 0.9] });
        if selected {
            hud.push_rect(x, y, 6.0, row_h, NEON_TEAL);
        }
        let label_col = if selected { [0.85, 1.0, 0.92, 1.0] } else { [0.80, 0.86, 0.94, 1.0] };
        hud.push_text(x + 26.0, y + 15.0, 2.2, item.label(), label_col);

        let value = settings.value_text(*item);
        let value_scale = 2.4;
        let value_x = x + row_w - 30.0 - text_width(&value, value_scale);
        let value_col = if selected { NEON_AMBER } else { [0.70, 0.80, 0.90, 1.0] };
        hud.push_text(value_x, y + 13.0, value_scale, &value, value_col);

        if selected {
            hud.push_text(value_x - 26.0, y + 18.0, 2.0, "-", NEON_TEAL);
            hud.push_text(x + row_w - 18.0, y + 18.0, 2.0, "+", NEON_TEAL);
        }
    }

    let hint_y = list_y + SettingsItem::ALL.len() as f32 * (row_h + gap) + 4.0;
    hud.push_rect(x, hint_y, row_w, 34.0, [0.03, 0.05, 0.08, 0.88]);
    hud.push_rect(x, hint_y, 3.0, 34.0, NEON_AMBER);
    hud.push_text(x + 16.0, hint_y + 11.0, 1.7, menu.selected_setting().hint(), [0.90, 0.94, 1.0, 1.0]);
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
    lobby: &LobbyHudState<'_>,
) {
    hud.clear();
    let w = size.0 as f32;
    let h = size.1 as f32;
    let cx = w * 0.5;
    let cy = h * 0.5;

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
            hud.push_text(cx - 42.0, cy + 26.0, 2.0, if hm.killed { "HEADSHOT!" } else { "DINK!" }, col);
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

    // 4. Top Match Bar (Deathmatch 10:00 in MP vs CT/T Rounds in Solo)
    let secs = match_state.timer.max(0.0) as u32;
    if lobby.connected {
        hud.push_rect(cx - 135.0, 12.0, 270.0, 38.0, [0.05, 0.07, 0.10, 0.78]);
        hud.push_text(cx - 122.0, 22.0, 2.3, &format!("DM {:02}:{:02}", secs / 60, secs % 60), [0.45, 0.95, 0.72, 1.0]);
        hud.push_text(cx + 12.0, 22.0, 2.2, &format!("K:{} D:{}", player.kills, player.deaths), [1.0, 1.0, 1.0, 1.0]);
    } else {
        hud.push_rect(cx - 110.0, 12.0, 220.0, 38.0, [0.05, 0.07, 0.10, 0.72]);
        hud.push_text(cx - 96.0, 22.0, 2.5, &format!("CT {}", match_state.ct_score), [0.4, 0.75, 1.0, 1.0]);
        hud.push_text(cx - 26.0, 22.0, 2.5, &format!("{:02}:{:02}", secs / 60, secs % 60), [1.0, 1.0, 1.0, 1.0]);
        hud.push_text(cx + 46.0, 22.0, 2.5, &format!("T {}", match_state.t_score), [1.0, 0.45, 0.3, 1.0]);
    }

    if let Some(c4) = &explosives.planted_c4 {
        hud.push_rect(cx - 88.0, 56.0, 176.0, 26.0, [0.55, 0.08, 0.08, 0.85]);
        hud.push_text(cx - 72.0, 62.0, 2.2, &format!("C4 ARMED {:.1}", c4.timer), [1.0, 0.9, 0.2, 1.0]);
    }

    if match_state.phase == RoundPhase::RoundEnd || (lobby.connected && player.hp <= 0.0 && !match_state.status_banner.is_empty()) {
        hud.push_rect(cx - 190.0, cy - 110.0, 380.0, 42.0, [0.05, 0.07, 0.10, 0.82]);
        hud.push_text(cx - 165.0, cy - 98.0, 2.5, &match_state.status_banner, [1.0, 0.9, 0.3, 1.0]);
    }

    // 5. Mini-Radar (Top-Left)
    let r_size = 136.0;
    let rx = 18.0;
    let ry = 18.0;
    hud.push_rect(rx, ry, r_size, r_size, [0.04, 0.06, 0.09, 0.75]);
    hud.push_rect(rx + r_size * 0.5 - 3.0, ry + r_size * 0.5 - 3.0, 6.0, 6.0, [0.2, 1.0, 0.4, 1.0]);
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
    hud.push_text(rx + 6.0, ry + r_size + 6.0, 1.8, &match_state.map_name, [0.8, 0.9, 1.0, 0.9]);

    // 6. Engine Telemetry & Controls (Top-Right)
    let env_txt = format!(
        "TOD {:02.0}:00  SNOW {:.0}%  FXAA {}",
        time_of_day,
        snow_intensity * 100.0,
        if fxaa_on { "ON" } else { "OFF" }
    );
    hud.push_rect(w - 310.0, 16.0, 294.0, 44.0, [0.04, 0.06, 0.09, 0.65]);
    hud.push_text(w - 300.0, 22.0, 1.7, &env_txt, [0.75, 0.92, 1.0, 0.95]);
    hud.push_text(w - 300.0, 40.0, 1.45, "[V]CAM [F1]SKY [F2]SNOW [B]BUY", [0.7, 0.75, 0.82, 0.9]);

    // Killfeed below telemetry
    for (idx, (msg, ttl)) in match_state.killfeed.iter().enumerate() {
        let a = (*ttl).min(1.0);
        hud.push_rect(w - 280.0, 70.0 + idx as f32 * 24.0, 264.0, 20.0, [0.05, 0.05, 0.08, a * 0.65]);
        hud.push_text(w - 272.0, 74.0 + idx as f32 * 24.0, 1.6, msg, [1.0, 0.88, 0.6, a]);
    }

    // 7. Bottom-Left HP, Armor, Money
    hud.push_rect(18.0, h - 72.0, 270.0, 54.0, [0.04, 0.06, 0.09, 0.78]);
    hud.push_text(30.0, h - 56.0, 3.0, &format!("HP {:3.0}", player.hp), [0.3, 1.0, 0.5, 1.0]);
    hud.push_text(155.0, h - 56.0, 2.5, &format!("AR {:3.0}", player.armor), [0.45, 0.8, 1.0, 1.0]);
    hud.push_text(30.0, h - 98.0, 2.5, &format!("${}", player.money), [0.45, 0.95, 0.4, 1.0]);

    // 8. Bottom-Right Weapon & Ammo
    hud.push_rect(w - 250.0, h - 72.0, 232.0, 54.0, [0.04, 0.06, 0.09, 0.78]);
    if let Some(weap) = player.active_weapon() {
        let spec = weap.kind.spec();
        hud.push_text(w - 236.0, h - 62.0, 2.0, spec.name, [0.95, 0.9, 0.65, 1.0]);
        if weap.reload_timer > 0.0 {
            hud.push_text(w - 236.0, h - 38.0, 2.2, "RELOADING...", [1.0, 0.5, 0.25, 1.0]);
        } else if spec.mag_size > 0 {
            hud.push_text(w - 236.0, h - 38.0, 2.5, &format!("{}/{}", weap.ammo_in_mag, weap.reserve), [1.0, 1.0, 1.0, 1.0]);
        }
    }

    // 9. Buy Menu Overlay [B]
    if match_state.buy_menu_open {
        hud.push_rect(cx - 210.0, cy - 165.0, 420.0, 325.0, [0.05, 0.08, 0.12, 0.90]);
        hud.push_text(cx - 190.0, cy - 148.0, 2.4, "BUY MENU [B TO CLOSE]", [1.0, 0.85, 0.3, 1.0]);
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
            hud.push_text(cx - 180.0, cy - 106.0 + i as f32 * 28.0, 2.0, line, [0.9, 0.95, 1.0, 1.0]);
        }
    } else if !cursor_locked && !lobby.open {
        hud.push_rect(cx - 170.0, cy + 48.0, 340.0, 34.0, [0.05, 0.07, 0.10, 0.85]);
        hud.push_text(cx - 150.0, cy + 56.0, 2.0, "CLICK WINDOW TO LOCK MOUSE", [1.0, 0.9, 0.4, 1.0]);
    }
    if player.bullet_time_blend > 0.05 {
        let a = player.bullet_time_blend.clamp(0.0, 1.0);
        hud.push_rect(cx - 118.0, 44.0, 236.0, 22.0, [0.18, 0.04, 0.03, 0.82 * a]);
        hud.push_text(cx - 102.0, 49.0, 1.7, "BULLET TIME  0.1x [TAB]", [1.0, 0.55, 0.25, a]);
    }

    // 10. Multiplayer HUD Badge & Remote Player Nametags
    if lobby.connected {
        let char_lbl = lobby.selected_char.map(|c| c.display_name()).unwrap_or("Sul");
        let badge = format!(
            "LOBBY #{} | {} ({}) | {} ONLINE [M]",
            lobby.lobby_code,
            lobby.username,
            char_lbl,
            lobby.remotes.len() + 1
        );
        hud.push_rect(14.0, 166.0, (badge.len() as f32 * 8.4 + 16.0).max(210.0), 22.0, [0.05, 0.11, 0.16, 0.82]);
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
                    hud.push_text(sx - tw * 0.5 + 6.0, sy - 14.0, 1.5, &tag, [0.85, 0.95, 1.0, 1.0]);
                }
            }
        }
    } else {
        hud.push_rect(14.0, 166.0, 210.0, 22.0, [0.05, 0.07, 0.11, 0.72]);
        hud.push_text(22.0, 171.0, 1.6, "[M] MULTIPLAYER LOBBY", [0.75, 0.85, 0.98, 0.95]);
    }

    // 11. Multiplayer Lobby & Character Select Overlay [M]
    if lobby.open {
        let bw = 520.0;
        let bh = 370.0;
        let bx = cx - bw * 0.5;
        let by = cy - bh * 0.5;
        hud.push_rect(bx, by, bw, bh, [0.04, 0.06, 0.10, 0.94]);
        hud.push_text(bx + 24.0, by + 20.0, 2.3, "GTCSA MULTIPLAYER LOBBY [M TO CLOSE]", [1.0, 0.85, 0.3, 1.0]);

        // Username field
        let u_bg = if !lobby.focus_code { [0.12, 0.20, 0.30, 0.95] } else { [0.08, 0.11, 0.16, 0.90] };
        hud.push_text(bx + 24.0, by + 64.0, 1.8, "USERNAME (REQUIRED):", [0.80, 0.88, 0.96, 1.0]);
        hud.push_rect(bx + 24.0, by + 88.0, 240.0, 32.0, u_bg);
        let u_disp = if !lobby.focus_code { format!("{}_", lobby.username) } else { lobby.username.to_string() };
        hud.push_text(bx + 34.0, by + 96.0, 2.0, &u_disp, [1.0, 1.0, 1.0, 1.0]);

        // 4-Digit Lobby ID field
        let c_bg = if lobby.focus_code { [0.12, 0.20, 0.30, 0.95] } else { [0.08, 0.11, 0.16, 0.90] };
        hud.push_text(bx + 290.0, by + 64.0, 1.8, "4-DIGIT LOBBY ID:", [0.80, 0.88, 0.96, 1.0]);
        hud.push_rect(bx + 290.0, by + 88.0, 190.0, 32.0, c_bg);
        let c_disp = if lobby.focus_code { format!("{}_", lobby.lobby_code) } else { lobby.lobby_code.to_string() };
        hud.push_text(bx + 300.0, by + 96.0, 2.0, &c_disp, [0.45, 0.95, 0.72, 1.0]);
        hud.push_text(bx + 24.0, by + 130.0, 1.5, "[TAB] SWITCH FIELD   [BACKSPACE] DELETE", [0.60, 0.70, 0.82, 1.0]);

        // Character Select (Required)
        hud.push_text(bx + 24.0, by + 168.0, 1.9, "CHOOSE CHARACTER (REQUIRED):", [1.0, 0.85, 0.3, 1.0]);
        let chars = [
            ("[1] SUL", CharacterChoice::Sul),
            ("[2] BOTTY", CharacterChoice::Botty),
            ("[3] NINJA", CharacterChoice::Ninja),
        ];
        for (idx, (label, ch)) in chars.iter().enumerate() {
            let selected = lobby.selected_char == Some(*ch);
            let card_x = bx + 24.0 + idx as f32 * 160.0;
            let card_col = if selected { [0.16, 0.42, 0.28, 0.96] } else { [0.09, 0.12, 0.18, 0.90] };
            let txt_col = if selected { [0.55, 1.0, 0.72, 1.0] } else { [0.88, 0.92, 0.98, 1.0] };
            hud.push_rect(card_x, by + 198.0, 148.0, 44.0, card_col);
            hud.push_text(card_x + 14.0, by + 212.0, 2.0, label, txt_col);
        }

        // Action prompt & status
        let ready = !lobby.username.trim().is_empty()
            && lobby.lobby_code.len() == 4
            && lobby.lobby_code.chars().all(|c| c.is_ascii_digit())
            && lobby.selected_char.is_some();
        let action_line = if lobby.connected {
            format!("CONNECTED TO LOBBY #{}   [ENTER] REJOIN   [D] DISCONNECT", lobby.lobby_code)
        } else if ready {
            format!("PRESS [ENTER] TO JOIN LOBBY #{}", lobby.lobby_code)
        } else {
            "ENTER USERNAME, 4-DIGIT ID, AND PICK [1/2/3] CHARACTER".to_string()
        };
        let act_col = if ready || lobby.connected { [0.45, 0.95, 0.65, 1.0] } else { [1.0, 0.65, 0.35, 1.0] };
        hud.push_text(bx + 24.0, by + 266.0, 1.8, &action_line, act_col);
        if !lobby.status.is_empty() {
            hud.push_text(bx + 24.0, by + 300.0, 1.6, lobby.status, [0.85, 0.90, 0.98, 1.0]);
        }
    }
}
