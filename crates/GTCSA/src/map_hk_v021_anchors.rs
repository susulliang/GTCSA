//! Data-only anchor catalogue for the v0.2.1 HK map expansion.
//!
//! The level owns the *placement* of extraction points and high-value loot, while the
//! raid/extraction systems live outside the map module.  Keeping the anchors here means
//! gameplay code can query stable ids/positions without the map hard-coding any raid rules.

use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorKind {
    Extraction,
    HighValueLoot,
}

#[derive(Clone, Copy, Debug)]
pub struct MapAnchor {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: AnchorKind,
    /// World-space anchor position (feet height for ground anchors, deck height for elevated ones).
    pub pos: Vec3,
    /// Suggested interaction/trigger radius in metres.
    pub radius: f32,
    /// 0 = street, 1 = L1 skywalk, 2 = L2 expressway/mall mezzanine, 3 = L3 roof/mall top.
    pub layer: u8,
}

/// Named extraction anchors requested for the v0.2.1 raid loop.
/// `Mid-Levels Helipad` sits on the new mall roof, `Star Ferry Pier Tunnel` closes the
/// Des Voeux west end and `MTR Emergency Exit` opens onto Queen's Road.
pub const EXTRACTION_ANCHORS: [MapAnchor; 3] = [
    MapAnchor {
        id: "exfil_midlevels_helipad",
        name: "Mid-Levels Helipad",
        kind: AnchorKind::Extraction,
        pos: Vec3::new(62.0, 18.30, -24.0),
        radius: 5.5,
        layer: 3,
    },
    MapAnchor {
        id: "exfil_star_ferry_tunnel",
        name: "Star Ferry Pier Tunnel",
        kind: AnchorKind::Extraction,
        pos: Vec3::new(-88.0, 0.25, -12.0),
        radius: 4.0,
        layer: 0,
    },
    MapAnchor {
        id: "exfil_mtr_emergency_exit",
        name: "MTR Emergency Exit",
        kind: AnchorKind::Extraction,
        pos: Vec3::new(16.0, 0.25, -79.0),
        radius: 3.0,
        layer: 0,
    },
];

/// High-value loot spawn anchors.  Positions are intentionally next to recognisable
/// landmarks so encounter design can decide risk/reward without touching map geometry.
pub const HIGH_VALUE_LOOT_ANCHORS: [MapAnchor; 8] = [
    MapAnchor {
        id: "loot_colonial_bank_vault",
        name: "Colonial Bank Vault",
        kind: AnchorKind::HighValueLoot,
        pos: Vec3::new(-62.0, 0.35, -18.9),
        radius: 2.2,
        layer: 0,
    },
    MapAnchor {
        id: "loot_tram_depot_cashbox",
        name: "Tram Depot Cash Box",
        kind: AnchorKind::HighValueLoot,
        pos: Vec3::new(-66.5, 0.45, -9.2),
        radius: 2.0,
        layer: 0,
    },
    MapAnchor {
        id: "loot_wet_market_reserve",
        name: "Wet Market Reserve",
        kind: AnchorKind::HighValueLoot,
        pos: Vec3::new(-83.0, 0.35, 3.0),
        radius: 2.4,
        layer: 0,
    },
    MapAnchor {
        id: "loot_midlevels_mezzanine",
        name: "Mid-Levels Mall Mezzanine",
        kind: AnchorKind::HighValueLoot,
        pos: Vec3::new(56.0, 10.95, -30.0),
        radius: 2.5,
        layer: 2,
    },
    MapAnchor {
        id: "loot_midlevels_skybridge",
        name: "Skybridge Stash",
        kind: AnchorKind::HighValueLoot,
        pos: Vec3::new(50.5, 10.95, -12.0),
        radius: 1.6,
        layer: 2,
    },
    MapAnchor {
        id: "loot_lkf_bar_backroom",
        name: "Lan Kwai Fong Bar Backroom",
        kind: AnchorKind::HighValueLoot,
        pos: Vec3::new(27.0, 6.35, -103.4),
        radius: 2.2,
        layer: 0,
    },
    MapAnchor {
        id: "loot_helipad_supply_crate",
        name: "Helipad Supply Crate",
        kind: AnchorKind::HighValueLoot,
        pos: Vec3::new(66.0, 18.35, -28.0),
        radius: 1.8,
        layer: 3,
    },
    MapAnchor {
        id: "loot_mtr_maintenance_locker",
        name: "MTR Maintenance Locker",
        kind: AnchorKind::HighValueLoot,
        pos: Vec3::new(16.0, 0.35, -82.5),
        radius: 1.5,
        layer: 0,
    },
];

/// Axis-aligned playable envelope for the expanded v0.2.1 map (metres, world space).
pub const PLAYABLE_BOUNDS_MIN: Vec3 = Vec3::new(-94.0, 0.0, -112.0);
pub const PLAYABLE_BOUNDS_MAX: Vec3 = Vec3::new(72.0, 20.0, 56.0);

pub fn extraction_anchors() -> &'static [MapAnchor] {
    &EXTRACTION_ANCHORS
}

pub fn high_value_loot_anchors() -> &'static [MapAnchor] {
    &HIGH_VALUE_LOOT_ANCHORS
}

pub fn extraction_anchor(id_or_name: &str) -> Option<MapAnchor> {
    EXTRACTION_ANCHORS
        .iter()
        .copied()
        .find(|a| a.id == id_or_name || a.name.eq_ignore_ascii_case(id_or_name))
}

pub fn loot_anchor(id_or_name: &str) -> Option<MapAnchor> {
    HIGH_VALUE_LOOT_ANCHORS
        .iter()
        .copied()
        .find(|a| a.id == id_or_name || a.name.eq_ignore_ascii_case(id_or_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extraction_anchor_names_are_stable() {
        for name in ["Mid-Levels Helipad", "Star Ferry Pier Tunnel", "MTR Emergency Exit"] {
            let a = extraction_anchor(name).expect("named extraction anchor must exist");
            assert_eq!(a.kind, AnchorKind::Extraction);
            assert!(a.radius > 0.0);
        }
    }

    #[test]
    fn all_anchors_are_inside_playable_bounds() {
        for a in EXTRACTION_ANCHORS.iter().chain(HIGH_VALUE_LOOT_ANCHORS.iter()) {
            assert!(a.pos.x >= PLAYABLE_BOUNDS_MIN.x && a.pos.x <= PLAYABLE_BOUNDS_MAX.x, "{} x", a.id);
            assert!(a.pos.y >= PLAYABLE_BOUNDS_MIN.y && a.pos.y <= PLAYABLE_BOUNDS_MAX.y, "{} y", a.id);
            assert!(a.pos.z >= PLAYABLE_BOUNDS_MIN.z && a.pos.z <= PLAYABLE_BOUNDS_MAX.z, "{} z", a.id);
        }
    }

    #[test]
    fn anchor_ids_are_unique() {
        let mut ids: Vec<&str> = EXTRACTION_ANCHORS
            .iter()
            .chain(HIGH_VALUE_LOOT_ANCHORS.iter())
            .map(|a| a.id)
            .collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(n, ids.len());
        assert_eq!(HIGH_VALUE_LOOT_ANCHORS.len(), 8);
    }
}
