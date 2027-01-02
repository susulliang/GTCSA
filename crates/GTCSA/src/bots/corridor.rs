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

// ---------------------------------------------------------------------------
// v0.3.1 WS-P3B — hero-zone crowd bands
// ---------------------------------------------------------------------------

/// Performance-preset ambient CQ pedestrian target (20–50 band).
pub const CQ_CROWD_TARGET_PERFORMANCE: usize = 20;
/// Standard-preset ambient CQ pedestrian target.
pub const CQ_CROWD_TARGET_STANDARD: usize = 32;
/// Ultra-preset ambient CQ pedestrian target.
pub const CQ_CROWD_TARGET_ULTRA: usize = 48;
/// Hard cap on ambient `CROWD_*` pedestrians so police / boss / gang slots are
/// never starved (the crowd only ever occupies its own named slots).
pub const CQ_CROWD_CAP: usize = 48;

/// Minquan Rd paver corridor sidewalk zones south-west of the plaza.
const CQ_MINQUAN_CROWD_ZONES: &[CorridorSpawnZone] = &[
    CorridorSpawnZone {
        id: "minquan_upper_sidewalk",
        role: CorridorNpcRole::Commuter,
        center_xz: (315.0, 757.0),
        axis_xz: (-0.52, 0.85),
        lateral_offset_m: 9.4,
        half_length_m: 12.0,
        half_width_m: 1.2,
        look_target_xz: (293.0, 793.0),
        weight: 1.2,
        recommended_speed_range: (0.34, 0.52),
    },
    CorridorSpawnZone {
        id: "minquan_lower_sidewalk",
        role: CorridorNpcRole::StallBrowser,
        center_xz: (271.5, 828.0),
        axis_xz: (-0.52, 0.85),
        lateral_offset_m: -9.4,
        half_length_m: 12.0,
        half_width_m: 1.2,
        look_target_xz: (250.0, 863.0),
        weight: 1.0,
        recommended_speed_range: (0.30, 0.46),
    },
];

/// Hongyadong cliff-terrace approach zone (above the cliff stack).
const CQ_HONGYADONG_CROWD_ZONES: &[CorridorSpawnZone] = &[CorridorSpawnZone {
    id: "hongyadong_cliff_terrace",
    role: CorridorNpcRole::OverlookWalker,
    center_xz: (520.3, 172.0),
    axis_xz: (0.94, -0.34),
    lateral_offset_m: 0.0,
    half_length_m: 10.0,
    half_width_m: 2.2,
    look_target_xz: (520.3, 159.1),
    weight: 1.1,
    recommended_speed_range: (0.0, 0.38),
}];

/// Authored hero-zone sidewalk anchors (Minquan corridor + Hongyadong approach).
pub fn cq_hero_crowd_zones() -> [&'static CorridorSpawnZone; 3] {
    [
        &CQ_MINQUAN_CROWD_ZONES[0],
        &CQ_MINQUAN_CROWD_ZONES[1],
        &CQ_HONGYADONG_CROWD_ZONES[0],
    ]
}

/// Which crowd band produced a sampled hero spawn (diagnostics and tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CqCrowdBand {
    PlazaRing,
    Corridor,
    StreetSidewalk,
    Minquan,
    Hongyadong,
}

/// One sampled hero-crowd spawn with its stroll route.
#[derive(Clone, Debug)]
pub struct HeroCrowdSpawn {
    pub spawn: Vec3,
    pub route: Vec<Vec3>,
    pub speed_scale: f32,
    pub yaw: f32,
    pub band: CqCrowdBand,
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
    sample_zone_slice(seed, cq_corridor_spawn_zones(), &is_blocked_xz)
}

fn sample_zone_slice(
    seed: u32,
    zones: &'static [CorridorSpawnZone],
    is_blocked_xz: &impl Fn(f32, f32) -> bool,
) -> Option<(Vec3, Vec<Vec3>, f32, f32, &'static CorridorSpawnZone)> {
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

/// Deterministic plaza ring stroll route around the Liberation Monument.
///
/// Rings sit outside the 18 m Ronan ring and inside the 106 x 102 m square so
/// pedestrians never cut across the monument clear zone or the surrounding
/// lots. Points carry `y = 0.0`; the caller grounds them with the plaza deck.
pub fn cq_plaza_ring_route(seed: u32) -> Vec<Vec3> {
    let radii = [20.0f32, 27.0, 34.0];
    let h = hash_u32(seed.wrapping_mul(0x27D4_EB2D) ^ 0x51A7_A000);
    let radius = radii[(h as usize) % radii.len()];
    let start = ((h >> 8) & 0xFFFF) as f32 / 65535.0 * std::f32::consts::TAU;
    let clockwise = (h & 0x1_0000) == 0;
    let steps = 8usize;
    let mut pts = Vec::with_capacity(steps);
    for k in 0..steps {
        let dir = if clockwise { 1.0 } else { -1.0 };
        let angle = start + dir * std::f32::consts::TAU * k as f32 / steps as f32;
        pts.push(Vec3::new(
            crate::city_chunks::geography_cq::MONUMENT_X + angle.cos() * radius,
            0.0,
            crate::city_chunks::geography_cq::MONUMENT_Z + angle.sin() * radius,
        ));
    }
    pts
}

/// Cached walk-sidewalk polylines derived from the compiled CQ street document.
///
/// Only drive+walk street sections are kept (pedestrian-only stair ways are
/// dropped), and the centreline is offset onto the sidewalk band by
/// `width / 2 - 1.4 m`. The cache is built once and is bounded by the document
/// size (no per-frame allocation).
fn cq_sidewalk_polylines() -> &'static [Vec<(f32, f32)>] {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Vec<Vec<(f32, f32)>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let Some(document) = crate::city_chunks::cq_street_document() else {
            return Vec::new();
        };
        let (bmin, bmax) = crate::city_chunks::geography_cq::playable_bounds();
        let mut out = Vec::new();
        for (index, section) in document.sections.iter().enumerate() {
            // Sidewalk routes only follow mixed streets with motor access:
            // foot-only stair ways never host a sidewalk crowd.
            if !section
                .access
                .contains(&crate::city_chunks::cq_street_contract::Access::Drive)
                || !section
                    .access
                    .contains(&crate::city_chunks::cq_street_contract::Access::Walk)
                || section.is_stairs()
                || section.xyz_m.len() < 2
            {
                continue;
            }
            let width = section.width_m.unwrap_or(0.0);
            if width < 4.0 {
                continue;
            }
            let offset = (width * 0.5 - 1.4).clamp(1.2, 5.5);
            let side = if index % 2 == 0 { 1.0f32 } else { -1.0 };
            let mut points = Vec::with_capacity(section.xyz_m.len());
            for (i, point) in section.xyz_m.iter().enumerate() {
                let prev = section.xyz_m[i.saturating_sub(1)];
                let next = section.xyz_m[(i + 1).min(section.xyz_m.len() - 1)];
                let tx = next[0] - prev[0];
                let tz = next[2] - prev[2];
                let len = (tx * tx + tz * tz).sqrt();
                let (rx, rz) = if len > 1e-4 {
                    (tz / len, -tx / len)
                } else {
                    (0.0, 0.0)
                };
                let x = point[0] + rx * offset * side;
                let z = point[2] + rz * offset * side;
                if x < bmin.x + 8.0 || x > bmax.x - 8.0 || z < bmin.z + 8.0 || z > bmax.z - 8.0 {
                    continue;
                }
                if points.last().is_none_or(|last: &(f32, f32)| {
                    (last.0 - x).powi(2) + (last.1 - z).powi(2) > 1.0
                }) {
                    points.push((x, z));
                }
            }
            if points.len() >= 2 {
                out.push(points);
            }
        }
        out
    })
}

fn sample_cq_sidewalk_route(
    seed: u32,
    is_blocked_xz: &impl Fn(f32, f32) -> bool,
) -> Option<HeroCrowdSpawn> {
    let lines = cq_sidewalk_polylines();
    if lines.is_empty() {
        return None;
    }
    for attempt in 0..16u32 {
        let h = hash_u32(
            seed.wrapping_mul(0x45D9_F3B)
                .wrapping_add(attempt.wrapping_mul(0x9E37_79B9)),
        );
        let line = &lines[(h as usize) % lines.len()];
        let start = ((h >> 10) as usize) % line.len();
        let forward = (h & 0x1_0000) == 0;
        let mut pts: Vec<Vec3> = Vec::with_capacity(4);
        let mut cursor = start;
        for _ in 0..4.min(line.len()) {
            let (x, z) = line[cursor];
            if !is_blocked_xz(x, z) {
                pts.push(Vec3::new(x, 0.0, z));
            }
            if forward {
                if cursor + 1 >= line.len() {
                    break;
                }
                cursor += 1;
            } else {
                if cursor == 0 {
                    break;
                }
                cursor -= 1;
            }
        }
        if pts.is_empty() {
            continue;
        }
        let spawn = pts[0];
        let (speed_lo, speed_hi) = (0.30f32, 0.50f32);
        let frac = ((h >> 16) & 0xFF) as f32 / 255.0;
        let (speed_scale, yaw) = if pts.len() >= 2 {
            let delta = pts[1] - pts[0];
            let dir = Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero();
            (
                speed_lo + (speed_hi - speed_lo) * frac,
                (-dir.x).atan2(-dir.z),
            )
        } else {
            (
                0.0,
                ((h >> 8) & 0xFF) as f32 / 255.0 * std::f32::consts::TAU,
            )
        };
        return Some(HeroCrowdSpawn {
            spawn,
            route: pts,
            speed_scale,
            yaw,
            band: CqCrowdBand::StreetSidewalk,
        });
    }
    None
}

fn sample_cq_plaza_ring(
    seed: u32,
    is_blocked_xz: &impl Fn(f32, f32) -> bool,
) -> Option<HeroCrowdSpawn> {
    for attempt in 0..8u32 {
        let sub = seed.wrapping_add(attempt.wrapping_mul(131));
        let route = cq_plaza_ring_route(sub);
        if route.len() < 2 || route.iter().any(|p| is_blocked_xz(p.x, p.z)) {
            continue;
        }
        let spawn = route[0];
        let delta = route[1] - route[0];
        let dir = Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero();
        let h = hash_u32(sub ^ 0x7A11_5EED);
        let frac = (h & 0xFFFF) as f32 / 65535.0;
        return Some(HeroCrowdSpawn {
            spawn,
            route,
            speed_scale: 0.30 + 0.18 * frac,
            yaw: (-dir.x).atan2(-dir.z),
            band: CqCrowdBand::PlazaRing,
        });
    }
    None
}

/// Samples one ambient pedestrian spawn for the hero zones: Jiefangbei plaza
/// rings, Minzu / Minquan sidewalk corridors, street-document sidewalks and the
/// Hongyadong approach. Deterministic for `seed`; `is_blocked_xz` rejects lots
/// and out-of-bounds points. Returns `None` only when every band is blocked.
pub fn sample_cq_hero_crowd_spawn(
    seed: u32,
    is_blocked_xz: impl Fn(f32, f32) -> bool,
) -> Option<HeroCrowdSpawn> {
    let branch = hash_u32(seed ^ 0xC0_5EED) % 100;
    for attempt in 0..10u32 {
        let sub = seed.wrapping_add(attempt.wrapping_mul(977));
        let picked = if attempt == 0 {
            match branch {
                0..22 => sample_cq_plaza_ring(sub, &is_blocked_xz),
                22..50 => sample_zone_slice(sub, cq_corridor_spawn_zones(), &is_blocked_xz).map(
                    |(spawn, route, speed_scale, yaw, _)| HeroCrowdSpawn {
                        spawn,
                        route,
                        speed_scale,
                        yaw,
                        band: CqCrowdBand::Corridor,
                    },
                ),
                50..78 => sample_cq_sidewalk_route(sub, &is_blocked_xz),
                78..92 => sample_zone_slice(sub, CQ_MINQUAN_CROWD_ZONES, &is_blocked_xz).map(
                    |(spawn, route, speed_scale, yaw, _)| HeroCrowdSpawn {
                        spawn,
                        route,
                        speed_scale,
                        yaw,
                        band: CqCrowdBand::Minquan,
                    },
                ),
                _ => sample_zone_slice(sub, CQ_HONGYADONG_CROWD_ZONES, &is_blocked_xz).map(
                    |(spawn, route, speed_scale, yaw, _)| HeroCrowdSpawn {
                        spawn,
                        route,
                        speed_scale,
                        yaw,
                        band: CqCrowdBand::Hongyadong,
                    },
                ),
            }
        } else {
            // Retry across bands when the chosen one is fully blocked.
            sample_cq_sidewalk_route(sub, &is_blocked_xz)
                .or_else(|| {
                    sample_zone_slice(sub, cq_corridor_spawn_zones(), &is_blocked_xz).map(
                        |(spawn, route, speed_scale, yaw, _)| HeroCrowdSpawn {
                            spawn,
                            route,
                            speed_scale,
                            yaw,
                            band: CqCrowdBand::Corridor,
                        },
                    )
                })
                .or_else(|| sample_cq_plaza_ring(sub, &is_blocked_xz))
        };
        if picked.is_some() {
            return picked;
        }
    }
    None
}
