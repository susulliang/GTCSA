//! Chongqing north-of-Jiefangbei -> Hongyadong corridor spawn zones and sampler.

use glam::Vec3;

use super::hash_u32;

/// Role archetype for ambient NPCs along the North-of-Jiefangbei -> Hongyadong corridor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum CorridorNpcRole {
    /// Wide-sidewalk commuters along Zone 1 Minzu Rd.
    Commuter,
    /// Photo / architecture observers on the Art Museum forecourt.
    PhotoObserver,
    /// Browsers and short queues near Zone 2 Linjiang food stalls.
    StallBrowser,
    /// Cafe patio pairs and cliffside lookouts along Zone 3 Daijiaxiang.
    CafePair,
    /// Night-market browsers and Bayu gate funnel crowds on Zone 4 Cangbai Rd.
    MarketCrowd,
    /// Scenic walkers overlooking Qiansimen bridge and Jialing riverside.
    OverlookWalker,
}

/// Safe sidewalk/plaza anchor zone aligned with the corridor coordinates
/// (river datum, `+z` south, strictly clear of road centerlines and cliff drops).
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct CorridorSpawnZone {
    pub id: &'static str,
    pub role: CorridorNpcRole,
    pub center_xz: (f32, f32),
    /// Unit direction along the sidewalk or promenade edge.
    pub axis_xz: (f32, f32),
    /// Safe perpendicular offset from the road centerline onto the sidewalk.
    pub lateral_offset_m: f32,
    pub half_length_m: f32,
    pub half_width_m: f32,
    /// Landmark, storefront, or scenic view to face when dwelling or idle.
    pub look_target_xz: (f32, f32),
    pub weight: f32,
    pub recommended_speed_range: (f32, f32),
}

const CQ_CORRIDOR_SPAWN_ZONES: &[CorridorSpawnZone] = &[
    // Zone 1 — Minzu Rd CBD (half_w = 15.0 m): west/east wide sidewalks.
    CorridorSpawnZone {
        id: "minzu_west_sidewalk",
        role: CorridorNpcRole::Commuter,
        center_xz: (412.0, 610.0),
        axis_xz: (0.58, -0.81),
        lateral_offset_m: -17.2,
        half_length_m: 26.0,
        half_width_m: 1.4,
        look_target_xz: (307.0, 539.4),
        weight: 1.4,
        recommended_speed_range: (0.38, 0.58),
    },
    CorridorSpawnZone {
        id: "minzu_east_sidewalk",
        role: CorridorNpcRole::Commuter,
        center_xz: (468.0, 533.0),
        axis_xz: (0.60, -0.80),
        lateral_offset_m: 17.2,
        half_length_m: 28.0,
        half_width_m: 1.4,
        look_target_xz: (499.9, 492.4),
        weight: 1.3,
        recommended_speed_range: (0.36, 0.56),
    },
    // Art Museum forecourt east of cq_hero:chongqing_art_museum (307.0, 539.4).
    CorridorSpawnZone {
        id: "art_museum_forecourt",
        role: CorridorNpcRole::PhotoObserver,
        center_xz: (336.0, 539.4),
        axis_xz: (0.0, 1.0),
        lateral_offset_m: 0.0,
        half_length_m: 12.0,
        half_width_m: 4.0,
        look_target_xz: (307.0, 539.4),
        weight: 1.5,
        recommended_speed_range: (0.0, 0.30),
    },
    // Zone 2 — Linjiang Branch Rd / Diwang Plaza (half_w = 5.0..7.0 m).
    CorridorSpawnZone {
        id: "linjiang_food_stalls",
        role: CorridorNpcRole::StallBrowser,
        center_xz: (556.0, 366.0),
        axis_xz: (-0.49, -0.87),
        lateral_offset_m: -7.4,
        half_length_m: 16.0,
        half_width_m: 1.0,
        look_target_xz: (542.0, 360.0),
        weight: 1.4,
        recommended_speed_range: (0.28, 0.42),
    },
    CorridorSpawnZone {
        id: "diwang_plaza_corner",
        role: CorridorNpcRole::StallBrowser,
        center_xz: (484.0, 304.0),
        axis_xz: (-0.97, -0.23),
        lateral_offset_m: 8.2,
        half_length_m: 14.0,
        half_width_m: 1.2,
        look_target_xz: (467.4, 297.7),
        weight: 1.1,
        recommended_speed_range: (0.26, 0.40),
    },
    // Zone 3 — Cangbai Rd West / Daijiaxiang (half_w = 7.0 m, south/cafe side away from cliff).
    CorridorSpawnZone {
        id: "daijiaxiang_cafe_lookout",
        role: CorridorNpcRole::CafePair,
        center_xz: (452.0, 252.0),
        axis_xz: (0.76, -0.65),
        lateral_offset_m: 8.8,
        half_length_m: 16.0,
        half_width_m: 1.1,
        look_target_xz: (452.0, 120.0),
        weight: 1.2,
        recommended_speed_range: (0.0, 0.34),
    },
    // Zone 4 — Cangbai Rd -> Hongyadong 11F (south shopfront side + Bayu gate funnel).
    CorridorSpawnZone {
        id: "cangbai_night_market",
        role: CorridorNpcRole::MarketCrowd,
        center_xz: (526.0, 206.0),
        axis_xz: (0.92, -0.39),
        lateral_offset_m: 8.8,
        half_length_m: 14.0,
        half_width_m: 1.2,
        look_target_xz: (544.8, 190.5),
        weight: 1.6,
        recommended_speed_range: (0.28, 0.44),
    },
    CorridorSpawnZone {
        id: "bayu_gate_funnel",
        role: CorridorNpcRole::MarketCrowd,
        center_xz: (544.8, 199.5),
        axis_xz: (0.94, -0.34),
        lateral_offset_m: 0.0,
        half_length_m: 9.0,
        half_width_m: 2.5,
        look_target_xz: (544.84, 147.37),
        weight: 1.7,
        recommended_speed_range: (0.0, 0.38),
    },
    // Overlooks — Qiansimen bridge approach & Jialing riverside.
    CorridorSpawnZone {
        id: "qiansimen_overlook",
        role: CorridorNpcRole::OverlookWalker,
        center_xz: (616.0, 174.0),
        axis_xz: (0.94, -0.34),
        lateral_offset_m: 8.6,
        half_length_m: 12.0,
        half_width_m: 1.1,
        look_target_xz: (645.5, 111.2),
        weight: 0.9,
        recommended_speed_range: (0.30, 0.46),
    },
    CorridorSpawnZone {
        id: "jiabin_riverside_promenade",
        role: CorridorNpcRole::OverlookWalker,
        center_xz: (132.0, 62.0),
        axis_xz: (1.0, 0.0),
        lateral_offset_m: 0.0,
        half_length_m: 18.0,
        half_width_m: 2.0,
        look_target_xz: (120.0, 20.0),
        weight: 0.8,
        recommended_speed_range: (0.30, 0.48),
    },
];

/// Authored safe NPC spawn zones along the Jiefangbei -> Hongyadong corridor.
#[allow(dead_code)]
pub fn cq_corridor_spawn_zones() -> &'static [CorridorSpawnZone] {
    CQ_CORRIDOR_SPAWN_ZONES
}

/// Deterministically samples a clear sidewalk/plaza spawn point, local stroll
/// route, recommended speed scale, and initial facing yaw from
/// [`cq_corridor_spawn_zones`].
///
/// The caller supplies `is_blocked_xz` (e.g. building AABB check) and lifts `y`
/// onto `geography_cq::terrain_y(x, z)`.
#[allow(dead_code)]
pub fn sample_cq_corridor_spawn(
    seed: u32,
    is_blocked_xz: impl Fn(f32, f32) -> bool,
) -> Option<(Vec3, Vec<Vec3>, f32, f32, &'static CorridorSpawnZone)> {
    let zones = cq_corridor_spawn_zones();
    let total_weight: f32 = zones.iter().map(|z| z.weight).sum();
    if zones.is_empty() || total_weight <= 0.0 {
        return None;
    }

    for attempt in 0..16u32 {
        let h = hash_u32(
            seed.wrapping_mul(0x9E37_79B9)
                .wrapping_add(attempt.wrapping_mul(0x85EB_CA6B)),
        );
        let pick = ((h & 0xFFFF) as f32 / 65535.0) * total_weight;
        let mut acc = 0.0;
        let mut zone = &zones[0];
        for z in zones {
            acc += z.weight;
            if pick <= acc {
                zone = z;
                break;
            }
        }

        let axis = glam::Vec2::new(zone.axis_xz.0, zone.axis_xz.1).normalize_or(glam::Vec2::X);
        let right = glam::Vec2::new(-axis.y, axis.x);
        let h2 = hash_u32(h ^ 0xA5A5_5A5A);
        let along = (((h2 & 0xFFFF) as f32 / 65535.0) * 2.0 - 1.0) * zone.half_length_m;
        let across = ((((h2 >> 16) & 0xFFFF) as f32 / 65535.0) * 2.0 - 1.0) * zone.half_width_m;
        let p = glam::Vec2::new(zone.center_xz.0, zone.center_xz.1)
            + axis * along
            + right * (zone.lateral_offset_m + across);

        if is_blocked_xz(p.x, p.y) {
            continue;
        }

        let spawn = Vec3::new(p.x, 0.0, p.y);
        let look = glam::Vec2::new(zone.look_target_xz.0, zone.look_target_xz.1) - p;
        let yaw = if look.length_squared() > 1e-3 {
            (-look.x).atan2(-look.y)
        } else {
            (-axis.x).atan2(-axis.y)
        };

        let (lo, hi) = zone.recommended_speed_range;
        let speed_frac =
            ((hash_u32(h2.wrapping_add(17)) & 0xFFFF) as f32 / 65535.0).clamp(0.0, 1.0);
        let speed_scale = if hi <= 0.01 {
            0.0
        } else {
            lo + (hi - lo) * speed_frac
        };

        let route = if speed_scale <= 0.01 {
            vec![spawn]
        } else {
            let mut pts = Vec::with_capacity(4);
            let span = (zone.half_length_m * 0.75).clamp(4.0, 14.0);
            let q1 = p + axis * span;
            let q2 = p + axis * span + right * zone.half_width_m.min(1.0);
            let q3 = p - axis * span;
            for cand in [p, q1, q2, q3] {
                if !is_blocked_xz(cand.x, cand.y) {
                    pts.push(Vec3::new(cand.x, 0.0, cand.y));
                }
            }
            if pts.is_empty() {
                pts.push(spawn);
            }
            pts
        };

        return Some((spawn, route, speed_scale, yaw, zone));
    }
    None
}
