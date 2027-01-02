//! Pure foreground UI ownership & notification priority resolver (v0.2.19).
//!
//! Ensures at most one modal owns the frame before any gameplay HUD, gunship
//! overlay, or floating label submits vertices.

/// Single resolved foreground UI owner for the current frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudOwner {
    Pause,
    Splash,
    Inventory,
    Lobby,
    FullMap,
    Play,
}

impl HudOwner {
    /// Resolve the highest-priority active surface from host flags.
    pub const fn resolve(
        pause_open: bool,
        menu_open: bool,
        inventory_open: bool,
        lobby_open: bool,
        minimap_full: bool,
    ) -> Self {
        if pause_open {
            Self::Pause
        } else if menu_open {
            Self::Splash
        } else if inventory_open {
            Self::Inventory
        } else if lobby_open {
            Self::Lobby
        } else if minimap_full {
            Self::FullMap
        } else {
            Self::Play
        }
    }

    /// Whether world-space overlays (gunship reticle, building labels) are
    /// allowed to draw over this owner.
    pub const fn allows_world_overlays(self) -> bool {
        matches!(self, Self::Play)
    }

    /// Whether active gameplay HUD panels (vitals, radar, weapon) should draw.
    /// Reserved for the HUD compositor; exercised by the ownership tests today.
    #[allow(dead_code)]
    pub const fn shows_play_hud(self) -> bool {
        matches!(self, Self::Play | Self::FullMap)
    }
}

/// Priority class for transient HUD alerts and toasts (reserved for the toast
/// queue; kept as part of the presentation contract).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AlertPriority {
    Ambient = 0,
    Objective = 1,
    Action = 2,
    Critical = 3,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_beats_every_other_owner() {
        assert_eq!(
            HudOwner::resolve(true, true, true, true, true),
            HudOwner::Pause
        );
        assert!(!HudOwner::Pause.allows_world_overlays());
        assert!(!HudOwner::Pause.shows_play_hud());
    }

    #[test]
    fn play_is_only_owner_allowing_world_overlays() {
        assert!(HudOwner::Play.allows_world_overlays());
        assert!(!HudOwner::Splash.allows_world_overlays());
        assert!(!HudOwner::Inventory.allows_world_overlays());
        assert!(!HudOwner::Lobby.allows_world_overlays());
        assert!(!HudOwner::FullMap.allows_world_overlays());
    }
}
