use glam::{Vec2, Vec3};

use crate::city_chunks::cq_roads;
use crate::city_chunks::cq_street_contract::{Access, Section, StreetDocument};
use crate::city_chunks::geography_cq;

use super::builders::{build_prop, yaw_of};
use super::{
    Buckets, LANDMARK_REACH_M, MAX_PLAZA_PROPS, MAX_SCATTER_PROPS, MIN_SPACING_M,
    MONUMENT_CLEAR_R_M, PLAZA_CELL_M, PLAZA_EDGE_BAND_M, PLAZA_EDGE_INSET_M, PlacedProp,
    PropCategory, PropZone, STREET_REACH_M, STREET_STATION_STEP_M,
};

// ---------------------------------------------------------------------------
// Deterministic hashing
// ---------------------------------------------------------------------------

fn ihash(a: u32, b: u32, c: u32) -> u32 {
    let mut h = a
        .wrapping_mul(374761393)
        .wrapping_add(b.wrapping_mul(668265263))
        .wrapping_add(c.wrapping_mul(1442695041));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

pub(super) fn hash01(a: u32, b: u32, c: u32) -> f32 {
    (ihash(a, b, c) >> 8) as f32 / 16_777_216.0
}

fn fnv1a(text: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in text.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

// ---------------------------------------------------------------------------
// Site exclusion
// ---------------------------------------------------------------------------

/// True when `(x, z)` lies inside any parcel footprint expanded by `pad`.
pub(super) fn inside_lot(x: f32, z: f32, pad: f32) -> bool {
    geography_cq::lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .any(|row| {
            let dx = x - row.center[0];
            let dz = z - row.center[1];
            let (s, c) = (-row.yaw_rad).sin_cos();
            let lx = dx * c - dz * s;
            let lz = dx * s + dz * c;
            lx.abs() < row.size[0] * 0.5 + pad && lz.abs() < row.size[1] * 0.5 + pad
        })
}

pub(super) fn inside_pit(x: f32, z: f32, margin: f32) -> bool {
    x >= geography_cq::PIT_X0 - margin
        && x <= geography_cq::PIT_X1 + margin
        && z >= geography_cq::PIT_Z0 - margin
        && z <= geography_cq::PIT_Z1 + margin
}

/// True when a scatter prop may not stand at `(x, z)`.
fn site_blocked(x: f32, z: f32, lot_pad: f32) -> bool {
    if !geography_cq::bounds_contain(Vec3::new(x, 0.0, z)) {
        return true;
    }
    if inside_lot(x, z, lot_pad) {
        return true;
    }
    let p = Vec2::new(x, z);
    if p.distance(Vec2::new(
        geography_cq::MONUMENT_X,
        geography_cq::MONUMENT_Z,
    )) < MONUMENT_CLEAR_R_M
    {
        return true;
    }
    if p.distance(Vec2::new(geography_cq::APPLE_X, geography_cq::APPLE_Z))
        < geography_cq::APPLE_PLATFORM_R_M + 5.5
    {
        return true;
    }
    if inside_pit(x, z, 2.5) {
        return true;
    }
    if crate::subway_line1::inside_entrance_well(x, z, 1.6) {
        return true;
    }
    false
}

/// Anchors of the fixed landmark prop clusters already shipped by the plaza
/// builders, so the scatter never double-dresses a spot that is already dense.
fn fixed_plaza_anchors() -> Vec<Vec2> {
    let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);
    let mut anchors = Vec::new();
    for deg in [6.0f32, 48.0, 132.0, 176.0] {
        let angle = deg.to_radians();
        anchors.push(monument + Vec2::new(angle.cos(), angle.sin()) * 35.8);
    }
    for (ox, oz) in [
        (-15.0f32, 16.0f32),
        (16.5, 14.5),
        (-18.0, -15.0),
        (19.0, -12.0),
        (13.5, 22.0),
        (-23.0, 9.0),
        (-14.5, 11.5),
        (24.0, 8.5),
        (-6.0, 29.0),
        (6.0, 29.0),
        (-29.0, -5.0),
        (-29.0, 5.0),
        (29.0, -5.0),
        (29.0, 5.0),
        (-9.0, 26.5),
        (9.0, 26.5),
        (-26.5, 9.0),
        (26.5, -9.0),
        (26.5, 22.0),
        (38.0, 18.0),
    ] {
        anchors.push(monument + Vec2::new(ox, oz));
    }
    anchors
}

// ---------------------------------------------------------------------------
// Placement
// ---------------------------------------------------------------------------

struct Cand {
    category: PropCategory,
    p: Vec2,
    yaw: f32,
    ground: f32,
    spacing: f32,
    variant: u32,
    span: f32,
}

pub(super) struct Placer {
    pub(super) buckets: Buckets,
    pub(super) placed: Vec<PlacedProp>,
    positions: Vec<Vec2>,
    fixed_anchors: Vec<Vec2>,
    pub(super) plaza_count: usize,
    pub(super) street_count: usize,
    pub(super) overhead_count: usize,
}

impl Placer {
    pub(super) fn new() -> Self {
        Self {
            buckets: Buckets::new(),
            placed: Vec::new(),
            positions: Vec::new(),
            fixed_anchors: fixed_plaza_anchors(),
            plaza_count: 0,
            street_count: 0,
            overhead_count: 0,
        }
    }

    fn can_place(&self, p: Vec2, spacing: f32) -> bool {
        if self
            .fixed_anchors
            .iter()
            .any(|anchor| anchor.distance(p) < 1.6)
        {
            return false;
        }
        self.positions.iter().all(|q| q.distance(p) >= spacing)
    }

    fn try_place(
        &mut self,
        cand: &Cand,
        zone: PropZone,
        section_index: Option<usize>,
        station_m: f32,
    ) -> bool {
        if self.placed.len() >= MAX_SCATTER_PROPS {
            return false;
        }
        if zone == PropZone::Plaza && self.plaza_count >= MAX_PLAZA_PROPS {
            return false;
        }
        if site_blocked(cand.p.x, cand.p.y, 0.35) {
            return false;
        }
        if !self.can_place(cand.p, cand.spacing.max(0.35)) {
            return false;
        }
        build_prop(
            &mut self.buckets,
            cand.category,
            cand.p,
            cand.yaw,
            cand.ground,
            cand.variant,
            cand.span,
        );
        self.placed.push(PlacedProp {
            category: cand.category,
            pos: Vec3::new(cand.p.x, cand.ground, cand.p.y),
            yaw: cand.yaw,
            scale: 1.0,
            zone,
            section_index,
            station_m,
        });
        self.positions.push(cand.p);
        match zone {
            PropZone::Plaza => self.plaza_count += 1,
            PropZone::Street => self.street_count += 1,
            PropZone::Overhead => self.overhead_count += 1,
        }
        true
    }
}

/// Expands a chosen category into one or more candidate props (clusters such as
/// bollard rows, e-bike clusters and bike docks stay coherent under thinning).
#[allow(clippy::too_many_arguments)]
fn expand_category(
    cands: &mut Vec<Cand>,
    category: PropCategory,
    anchor: Vec2,
    outward: Vec2,
    tangent: Vec2,
    ground: f32,
    variant: u32,
) {
    let out_yaw = yaw_of(outward);
    let tan_yaw = yaw_of(tangent);
    match category {
        PropCategory::Bollard => {
            for (i, offset) in [-1.15f32, 0.0, 1.15].iter().enumerate() {
                let p = anchor + tangent * *offset;
                cands.push(Cand {
                    category,
                    p,
                    yaw: out_yaw,
                    ground,
                    spacing: 0.95,
                    variant: variant.wrapping_add(i as u32 * 7),
                    span: 0.0,
                });
            }
        }
        PropCategory::EbikeCluster => {
            let count = 3 + (variant % 2) as usize;
            for i in 0..count {
                // Parked in a row parallel to the kerb, one bike per ~0.58 m.
                let p = anchor + outward * (0.25 + i as f32 * 0.58);
                cands.push(Cand {
                    category,
                    p,
                    yaw: tan_yaw + (hash01(variant, i as u32, 5) - 0.5) * 0.18,
                    ground,
                    spacing: 0.45,
                    variant: variant.wrapping_add(i as u32 * 13),
                    span: 0.0,
                });
            }
        }
        PropCategory::BikeDock => {
            cands.push(Cand {
                category,
                p: anchor,
                // Rail runs along the kerb, bikes stand across it.
                yaw: out_yaw,
                ground,
                spacing: 2.0,
                variant,
                span: 0.0,
            });
        }
        PropCategory::VendingMachine => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: yaw_of(-outward),
                ground,
                spacing: 1.1,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Stall => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 2.4,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Bench => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 1.7,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Planter => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 1.4,
                variant,
                span: 0.0,
            });
        }
        PropCategory::UtilityBox => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 1.7,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Barrier => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 1.8,
                variant,
                span: 0.0,
            });
        }
        PropCategory::SignStand => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: tan_yaw,
                ground,
                spacing: 1.0,
                variant,
                span: 0.0,
            });
        }
        PropCategory::NeonBoard => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: tan_yaw,
                ground,
                spacing: 1.1,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Bin
        | PropCategory::Cone
        | PropCategory::Umbrella
        | PropCategory::InfoTotem => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: MIN_SPACING_M,
                variant,
                span: 0.0,
            });
        }
        PropCategory::OverheadCable => {}
    }
}

/// Hero plaza: hashed cells over the Jiefangbei footprint, clustered on the rim.
pub(super) fn place_plaza(pl: &mut Placer) {
    let (x0, x1, z0, z1) = geography_cq::plaza_rect_m();
    let deck = geography_cq::plaza_walk_y();
    let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);
    let inset = PLAZA_EDGE_INSET_M;
    let cell = PLAZA_CELL_M;
    let nx = ((x1 - x0 - 2.0 * inset) / cell).floor().max(1.0) as i32;
    let nz = ((z1 - z0 - 2.0 * inset) / cell).floor().max(1.0) as i32;

    'plaza: for cz in 0..nz {
        for cx in 0..nx {
            if pl.plaza_count >= MAX_PLAZA_PROPS {
                break 'plaza;
            }
            let (ucx, ucz) = (cx as u32, cz as u32);
            let x = x0 + inset + (cx as f32 + 0.15 + 0.70 * hash01(ucx, ucz, 11)) * cell;
            let z = z0 + inset + (cz as f32 + 0.15 + 0.70 * hash01(ucx, ucz, 12)) * cell;
            let p = Vec2::new(x, z);
            let edge = -geography_cq::plaza_outside_m(x, z);
            let radial = p - monument;
            let radial = if radial.length_squared() > 1e-6 {
                radial.normalize()
            } else {
                Vec2::X
            };
            let tangent = Vec2::new(-radial.y, radial.x);
            let interior = edge > PLAZA_EDGE_BAND_M;
            let roll0 = ihash(ucx, ucz, 13) % 1000;
            if interior {
                if roll0 >= 140 {
                    continue;
                }
            } else if roll0 >= 860 {
                continue;
            }
            let variant = ihash(ucx, ucz, 22);
            let roll = ihash(ucx, ucz, 21) % 1000;
            let mut cands: Vec<Cand> = Vec::new();

            if interior {
                match roll % 3 {
                    0 => {
                        expand_category(
                            &mut cands,
                            PropCategory::Bench,
                            p,
                            radial,
                            tangent,
                            deck,
                            variant,
                        );
                        expand_category(
                            &mut cands,
                            PropCategory::Bin,
                            p + tangent * 1.5,
                            radial,
                            tangent,
                            deck,
                            variant.wrapping_add(3),
                        );
                    }
                    1 => expand_category(
                        &mut cands,
                        PropCategory::Planter,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    ),
                    _ => expand_category(
                        &mut cands,
                        PropCategory::Bench,
                        p,
                        -radial,
                        tangent,
                        deck,
                        variant,
                    ),
                }
            } else if roll < 180 {
                // Seating cluster: bench + bin (+ optional second bench).
                expand_category(
                    &mut cands,
                    PropCategory::Bench,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
                expand_category(
                    &mut cands,
                    PropCategory::Bin,
                    p + tangent * 1.45,
                    radial,
                    tangent,
                    deck,
                    variant.wrapping_add(5),
                );
                if variant % 3 == 0 {
                    expand_category(
                        &mut cands,
                        PropCategory::Bench,
                        p + tangent * 3.0,
                        -radial,
                        tangent,
                        deck,
                        variant.wrapping_add(9),
                    );
                }
            } else if roll < 380 {
                expand_category(
                    &mut cands,
                    PropCategory::Planter,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
                expand_category(
                    &mut cands,
                    PropCategory::Bin,
                    p + tangent * 1.25,
                    radial,
                    tangent,
                    deck,
                    variant.wrapping_add(5),
                );
            } else if roll < 450 {
                if edge <= 10.0 {
                    expand_category(
                        &mut cands,
                        PropCategory::InfoTotem,
                        p,
                        -radial,
                        tangent,
                        deck,
                        variant,
                    );
                } else {
                    expand_category(
                        &mut cands,
                        PropCategory::Planter,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                }
            } else if roll < 560 {
                expand_category(
                    &mut cands,
                    PropCategory::Bin,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
                if variant % 2 == 0 {
                    expand_category(
                        &mut cands,
                        PropCategory::Bin,
                        p + tangent * 1.35,
                        radial,
                        tangent,
                        deck,
                        variant.wrapping_add(5),
                    );
                }
            } else if roll < 650 {
                if edge <= 12.0 && variant % 2 == 0 {
                    expand_category(
                        &mut cands,
                        PropCategory::BikeDock,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                } else {
                    expand_category(
                        &mut cands,
                        PropCategory::EbikeCluster,
                        p - radial * 0.8,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                }
            } else if roll < 740 {
                expand_category(
                    &mut cands,
                    PropCategory::Bollard,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
            } else if roll < 830 {
                if edge <= 11.0 {
                    expand_category(
                        &mut cands,
                        PropCategory::VendingMachine,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                } else {
                    expand_category(
                        &mut cands,
                        PropCategory::Planter,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                }
            } else if roll < 910 {
                expand_category(
                    &mut cands,
                    PropCategory::Umbrella,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
                expand_category(
                    &mut cands,
                    PropCategory::SignStand,
                    p + tangent * 1.4,
                    radial,
                    tangent,
                    deck,
                    variant.wrapping_add(5),
                );
            } else if edge <= 9.0 {
                expand_category(
                    &mut cands,
                    PropCategory::Stall,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
            } else {
                expand_category(
                    &mut cands,
                    PropCategory::Bench,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
            }

            for cand in &cands {
                if pl.plaza_count >= MAX_PLAZA_PROPS {
                    break;
                }
                pl.try_place(cand, PropZone::Plaza, None, 0.0);
            }
        }
    }
}

struct StationPlan {
    station: f32,
    cands: Vec<Cand>,
}

fn street_eligible(section: &Section) -> bool {
    section.layer == 0
        && section.xyz_m.len() >= 2
        && section.length_m() >= 4.0
        && section
            .access
            .iter()
            .any(|access| matches!(access, Access::Walk | Access::Drive))
}

fn section_mid_xz(section: &Section) -> Vec2 {
    let count = section.xyz_m.len().max(1) as f32;
    let mut x = 0.0;
    let mut z = 0.0;
    for point in &section.xyz_m {
        x += point[0];
        z += point[2];
    }
    Vec2::new(x / count, z / count)
}

fn section_in_reach(section: &Section) -> bool {
    let mid = section_mid_xz(section);
    let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);
    if mid.distance(monument) <= STREET_REACH_M {
        return true;
    }
    geography_cq::CQ_LANDMARKS
        .iter()
        .any(|landmark| mid.distance(landmark.center) <= LANDMARK_REACH_M)
}

fn pick_kerb_category(
    district: crate::metamap::schema::DistrictId,
    roll: u32,
    corridor_half: f32,
    drive: bool,
    variant: u32,
    has_lot: bool,
) -> PropCategory {
    use crate::metamap::schema::DistrictId;
    let jiefangbei = district == DistrictId::Jiefangbei;
    if jiefangbei {
        match roll {
            0..=109 => PropCategory::Bollard,
            110..=209 => PropCategory::Bin,
            210..=329 => PropCategory::Bench,
            330..=409 => PropCategory::Planter,
            410..=499 if corridor_half >= 3.2 => PropCategory::BikeDock,
            410..=599 => PropCategory::EbikeCluster,
            600..=679 if corridor_half >= 3.2 => PropCategory::VendingMachine,
            600..=739 => PropCategory::UtilityBox,
            740..=779 => PropCategory::Cone,
            780..=819 => PropCategory::Barrier,
            820..=869 if has_lot => PropCategory::NeonBoard,
            820..=869 => PropCategory::Planter,
            870..=929 if has_lot => PropCategory::SignStand,
            870..=929 => PropCategory::Bollard,
            _ => {
                if drive && variant % 2 == 0 {
                    PropCategory::Bollard
                } else {
                    PropCategory::Planter
                }
            }
        }
    } else {
        match roll {
            0..=99 => PropCategory::Bollard,
            100..=179 => PropCategory::Bin,
            180..=259 => PropCategory::Cone,
            260..=339 => PropCategory::Barrier,
            340..=439 if corridor_half >= 4.0 => PropCategory::Stall,
            340..=539 => PropCategory::Umbrella,
            540..=639 if has_lot => PropCategory::NeonBoard,
            540..=639 => PropCategory::Planter,
            640..=719 => PropCategory::EbikeCluster,
            720..=779 if has_lot => PropCategory::SignStand,
            720..=779 => PropCategory::Bollard,
            780..=839 => PropCategory::Planter,
            840..=899 if corridor_half >= 3.2 => PropCategory::VendingMachine,
            _ => PropCategory::Bench,
        }
    }
}

fn pick_threshold_category(roll: u32, corridor_half: f32) -> PropCategory {
    if roll < 120 {
        PropCategory::SignStand
    } else if roll < 230 {
        PropCategory::Planter
    } else if roll < 330 {
        PropCategory::Umbrella
    } else if roll < 420 && corridor_half >= 4.2 {
        PropCategory::Stall
    } else if roll < 520 {
        PropCategory::NeonBoard
    } else if roll < 610 && corridor_half >= 3.4 {
        PropCategory::VendingMachine
    } else if roll < 720 {
        PropCategory::Bin
    } else if roll < 800 {
        PropCategory::EbikeCluster
    } else if roll < 880 && corridor_half >= 3.2 {
        PropCategory::BikeDock
    } else {
        PropCategory::Bench
    }
}

/// Maximum lateral search past the corridor kerb edge for an opposing wall (m).
pub(super) const MAX_CABLE_WALL_SEARCH_M: f32 = 6.0;
/// Cable embed depth into each opposing building lot footprint (m).
pub(super) const CABLE_WALL_EMBED_M: f32 = 0.30;
/// Shortest and longest valid overhead cable span between opposing walls (m).
pub(super) const MIN_CABLE_SPAN_M: f32 = 3.6;
pub(super) const MAX_CABLE_SPAN_M: f32 = 18.0;

/// Searches outward along `+dir` from `corridor_half` to find the nearest
/// building lot edge within `MAX_CABLE_WALL_SEARCH_M`.
fn nearest_lot_edge(center: Vec2, dir: Vec2, corridor_half: f32) -> Option<f32> {
    let mut d = (corridor_half + 0.2).max(0.5);
    let max_d = corridor_half + MAX_CABLE_WALL_SEARCH_M;
    while d <= max_d {
        let p = center + dir * d;
        if inside_lot(p.x, p.y, 0.0) {
            return Some(d);
        }
        d += 0.4;
    }
    None
}

/// Finds a valid opposing-wall anchor pair for an overhead cable at `center`.
/// Returns `Some((midpoint, span))` only when both `+side` and `-side` hit a
/// real building lot within range and the resulting span stays within
/// `[MIN_CABLE_SPAN_M, MAX_CABLE_SPAN_M]`.
pub(super) fn find_opposing_lot_span(
    center: Vec2,
    side: Vec2,
    corridor_half: f32,
) -> Option<(Vec2, f32)> {
    let d_pos = nearest_lot_edge(center, side, corridor_half)?;
    let d_neg = nearest_lot_edge(center, -side, corridor_half)?;
    let span = d_pos + d_neg + CABLE_WALL_EMBED_M * 2.0;
    if !(MIN_CABLE_SPAN_M..=MAX_CABLE_SPAN_M).contains(&span) {
        return None;
    }
    let anchor = center + side * ((d_pos - d_neg) * 0.5);
    Some((anchor, span))
}

fn section_station_plans(
    section: &Section,
    sh: u32,
    tuning: &cq_roads::RoadTuning,
) -> Vec<StationPlan> {
    let length = section.length_m();
    let drive = section.access.contains(&Access::Drive);
    let half_cw = cq_roads::carriageway_width(section) * 0.5;
    let corridor_half = cq_roads::corridor_half_m(section, tuning);
    if corridor_half < 1.25 {
        return Vec::new();
    }
    let rise = cq_roads::pavement_edge_rise_m(section);
    let step = STREET_STATION_STEP_M;
    let offset = hash01(sh, 1, 7) * step;
    if length <= offset + 0.5 {
        return Vec::new();
    }
    let count = ((length - offset) / step).floor() as u32 + 1;
    let mut plans = Vec::with_capacity(count as usize);
    for k in 0..count {
        let local_s = (offset + k as f32 * step).min(length);
        let station = section.station0_m + local_s;
        let Ok(sample) = section.sample(station) else {
            continue;
        };
        let base = Vec3::from_array(sample.xyz);
        let tangent = Vec2::new(sample.tangent[0], sample.tangent[2]).normalize_or_zero();
        let side = Vec2::new(sample.side[0], sample.side[2]).normalize_or_zero();
        if tangent.length_squared() < 0.5 || side.length_squared() < 0.5 {
            continue;
        }
        let center = Vec2::new(base.x, base.z);
        let ground = base.y + rise;
        let mut cands = Vec::new();
        for side_index in 0..2u32 {
            let sign = if side_index == 0 { -1.0 } else { 1.0 };
            let outward = side * sign;
            let salt = 100 + side_index * 53;
            let roll = ihash(sh, k, salt) % 1000;
            let variant = ihash(sh, k, salt + 1);
            let lat = if drive {
                (corridor_half - 0.78).max(half_cw + 0.42)
            } else {
                (corridor_half - 0.55).max(0.30)
            };
            if lat > corridor_half - 0.10 {
                continue;
            }
            let p = center + outward * lat;
            if geography_cq::plaza_outside_m(p.x, p.y) < 0.0 {
                continue;
            }
            let probe = center + outward * (corridor_half + 2.2);
            let probe_far = center + outward * (corridor_half + 4.5);
            let has_lot =
                inside_lot(probe.x, probe.y, 0.0) || inside_lot(probe_far.x, probe_far.y, 0.0);
            if has_lot && roll < 600 {
                let tlat = if drive {
                    (corridor_half - 1.15).max(half_cw + 0.55)
                } else {
                    (corridor_half - 0.85).max(0.35)
                };
                if tlat > corridor_half - 0.05 {
                    continue;
                }
                let tp = center + outward * tlat;
                if geography_cq::plaza_outside_m(tp.x, tp.y) < 0.0 || site_blocked(tp.x, tp.y, 0.32)
                {
                    continue;
                }
                let r2 = ihash(sh, k, salt + 2) % 1000;
                let category = pick_threshold_category(r2, corridor_half);
                expand_category(&mut cands, category, tp, outward, tangent, ground, variant);
            } else if roll < 940 {
                let district = geography_cq::district_of(p.x, p.y);
                let category =
                    pick_kerb_category(district, roll, corridor_half, drive, variant, has_lot);
                let kp = if category == PropCategory::Bollard && drive {
                    center + outward * (half_cw + 0.55)
                } else {
                    p
                };
                if geography_cq::plaza_outside_m(kp.x, kp.y) < 0.0 || site_blocked(kp.x, kp.y, 0.32)
                {
                    continue;
                }
                expand_category(&mut cands, category, kp, outward, tangent, ground, variant);
            }
        }
        // Overhead cable / laundry runs on narrow streets strictly between two
        // opposing building lots — never floating over open terrain.
        if corridor_half <= 8.5 && geography_cq::plaza_outside_m(center.x, center.y) >= 1.0 {
            let oh_roll = ihash(sh, k, 977) % 1000;
            if oh_roll < 190
                && !cands
                    .iter()
                    .any(|c| c.category == PropCategory::OverheadCable)
                && let Some((anchor, span)) = find_opposing_lot_span(center, side, corridor_half)
                && !site_blocked(anchor.x, anchor.y, 0.2)
            {
                cands.push(Cand {
                    category: PropCategory::OverheadCable,
                    p: anchor,
                    yaw: yaw_of(tangent),
                    ground,
                    spacing: 2.4,
                    variant: ihash(sh, k, 978),
                    span,
                });
            }
        }
        if !cands.is_empty() {
            plans.push(StationPlan { station, cands });
        }
    }
    plans
}

pub(super) fn place_streets(pl: &mut Placer, document: &StreetDocument) -> (f32, usize) {
    let eligible: Vec<(usize, &Section)> = document
        .sections
        .iter()
        .enumerate()
        .filter(|(_, section)| street_eligible(section) && section_in_reach(section))
        .collect();
    let total_len: f32 = eligible.iter().map(|(_, s)| s.length_m()).sum();
    if total_len <= 0.0 {
        return (0.0, 0);
    }
    let budget = MAX_SCATTER_PROPS.saturating_sub(pl.placed.len());
    let tuning = cq_roads::RoadTuning::default();
    let mut sections_used = 0usize;
    for (index, section) in eligible {
        if pl.placed.len() >= MAX_SCATTER_PROPS {
            break;
        }
        let len = section.length_m();
        let sh = fnv1a(&section.id);
        let exact = len / total_len * budget as f32;
        let mut quota = exact.floor() as usize;
        if hash01(sh, 0, 991) < exact.fract() {
            quota += 1;
        }
        if quota == 0 {
            continue;
        }
        let plans = section_station_plans(section, sh, &tuning);
        let total_cands: usize = plans.iter().map(|plan| plan.cands.len()).sum();
        if total_cands == 0 {
            continue;
        }
        sections_used += 1;
        let mut acc = 0.0f32;
        let mut taken = 0usize;
        for plan in &plans {
            if pl.placed.len() >= MAX_SCATTER_PROPS {
                break;
            }
            acc += plan.cands.len() as f32 * quota as f32 / total_cands as f32;
            if acc >= 1.0 - 1e-6 && taken < quota {
                acc -= (acc.floor() as usize).max(1) as f32;
                for cand in &plan.cands {
                    if pl.placed.len() >= MAX_SCATTER_PROPS {
                        break;
                    }
                    let zone = if cand.category == PropCategory::OverheadCable {
                        PropZone::Overhead
                    } else {
                        PropZone::Street
                    };
                    if pl.try_place(cand, zone, Some(index), plan.station) {
                        taken += 1;
                    }
                }
            }
        }
    }
    (total_len, sections_used)
}
