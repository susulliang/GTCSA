//! Single source of contextual action/key prompt strings (v0.2.19).
//!
//! Keeps on-screen hints aligned with the actual input reducers (`M` for map,
//! `Z` for lobby, `I` for inventory, `J` for journal) so stale prompts like
//! `[M TO CLOSE]` on the lobby overlay cannot recur.

use crate::menu::SplashScreen;

pub const KEY_MAP: &str = "M";
pub const KEY_LOBBY: &str = "Z";
pub const KEY_INVENTORY: &str = "I";
pub const KEY_JOURNAL: &str = "J";
pub const KEY_ESCAPE: &str = "Esc";
pub const KEY_CONFIRM: &str = "Enter";

/// Contextual city/district subtitle for the boot splash menu.
pub fn city_subtitle(map_label: &str) -> &'static str {
    let lower = map_label.to_ascii_lowercase();
    if lower.contains("chongqing") || lower.contains("cq") || lower.contains("jiefangbei") {
        "Chongqing · Jiefangbei CBD"
    } else if lower.contains("hong kong") || lower.contains("hk") || lower.contains("central") {
        "Hong Kong · Central District"
    } else {
        "Urban Tactical Sandbox"
    }
}

/// Concise footer prompt for each splash menu screen.
pub fn splash_footer(screen: SplashScreen) -> &'static str {
    match screen {
        SplashScreen::Main => {
            "Up/Down Select   Left/Right Change city or character   Enter Confirm   6 Exit"
        }
        SplashScreen::ModeSelect => "Up/Down Select mode   Enter Start   Esc Back",
        SplashScreen::Settings => "Up/Down Select   Left/Right Adjust   R Reset   Esc Back",
    }
}

/// Concise footer prompt for the in-game pause menu.
pub fn pause_footer() -> &'static str {
    "Up/Down Select   Left/Right Quality   Enter Confirm   Esc Resume"
}

/// Header for the multiplayer lobby overlay, bound to [`KEY_LOBBY`].
pub fn lobby_header() -> String {
    format!("Multiplayer lobby   [{KEY_LOBBY} / {KEY_ESCAPE}] Close")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lobby_header_names_z_not_m() {
        let header = lobby_header();
        assert!(header.contains("[Z"), "expected Z binding in {header}");
        assert!(!header.contains("M TO CLOSE"));
    }

    #[test]
    fn city_subtitle_matches_selected_city() {
        assert_eq!(city_subtitle("Chongqing CBD"), "Chongqing · Jiefangbei CBD");
        assert_eq!(city_subtitle("Hong Kong"), "Hong Kong · Central District");
    }
}
