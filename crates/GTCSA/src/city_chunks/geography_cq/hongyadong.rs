//! 12-story Hongyadong (`洪崖洞`) diaojiaolou cliffside complex.

use super::*;

pub(super) const HONGYADONG_CENTER: Vec2 = Vec2::new(544.84, 147.37);
pub(super) const HONGYADONG_FLOORS: usize = 12;

/// Resolve an authored road point by its Chinese name and nearest centreline
/// segment. The output Y is already rebased to the game river datum.
pub(super) fn hongyadong_named_road_point(
    name_zh: &str,
    target: Vec2,
    max_distance: f32,
) -> Option<Vec3> {
    let document = crate::city_chunks::cq_street_document()?;
    let name_ids: std::collections::HashSet<&str> = document
        .names
        .iter()
        .filter(|name| name.zh == name_zh)
        .map(|name| name.id.as_str())
        .collect();
    if name_ids.is_empty() {
        return None;
    }
    let mut nearest: Option<(f32, Vec3)> = None;
    for section in &document.sections {
        if !section
            .access
            .contains(&super::super::cq_street_contract::Access::Walk)
            || !section
                .name_id
                .as_deref()
                .is_some_and(|id| name_ids.contains(id))
        {
            continue;
        }
        for pair in section.xyz_m.windows(2) {
            let a = Vec2::new(pair[0][0], pair[0][2]);
            let b = Vec2::new(pair[1][0], pair[1][2]);
            let delta = b - a;
            let t = ((target - a).dot(delta) / delta.length_squared().max(1e-6)).clamp(0.0, 1.0);
            let xz = a.lerp(b, t);
            let distance = xz.distance(target);
            if nearest.is_none_or(|(best, _)| distance < best) {
                let y = pair[0][1] + (pair[1][1] - pair[0][1]) * t;
                nearest = Some((distance, Vec3::new(xz.x, y, xz.y)));
            }
        }
    }
    nearest
        .filter(|(distance, _)| *distance <= max_distance)
        .map(|(_, point)| point)
}

pub(super) fn hongyadong_road_levels() -> Option<(HongyadongRoadLevel, HongyadongRoadLevel)> {
    let center = Vec2::new(544.84, 147.37);
    let yaw = -0.351_f32;
    let (sy, cy) = yaw.sin_cos();
    let fwd = Vec2::new(sy, -cy);
    let right = Vec2::new(-fwd.y, fwd.x);
    let low = hongyadong_named_road_point("嘉陵江滨江路", Vec2::new(518.24, 111.327), 20.0)?;
    let high = hongyadong_named_road_point("沧白路", Vec2::new(474.18, 233.601), 20.0)?;
    let local = |pos: Vec3| {
        let offset = Vec2::new(pos.x, pos.z) - center;
        HongyadongRoadLevel {
            pos,
            lateral: offset.dot(right),
            depth: offset.dot(fwd),
        }
    };
    let low = local(low);
    let high = local(high);
    (high.pos.y > low.pos.y + 35.0).then_some((low, high))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct HongyadongRoadLevel {
    pub(super) pos: Vec3,
    pub(super) lateral: f32,
    pub(super) depth: f32,
}

/// The stack's local frame, shared with the vertical-circulation stream so a
/// lift core lands on the galleries it is supposed to serve instead of on a
/// copy of the storey maths.
#[derive(Clone, Copy, Debug)]
pub(super) struct HongyadongFrame {
    pub center: Vec2,
    pub right: Vec2,
    pub fwd: Vec2,
    pub yaw: f32,
    pub y_low: f32,
    pub y_high: f32,
    pub front_low: f32,
    pub front_high: f32,
    pub lateral_low: f32,
    pub lateral_high: f32,
}

impl HongyadongFrame {
    pub(super) fn floor_y(&self, floor: usize) -> f32 {
        self.y_low + (self.y_high - self.y_low) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32
    }

    pub(super) fn floor_front(&self, floor: usize) -> f32 {
        self.front_low
            + (self.front_high - self.front_low) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32
    }

    pub(super) fn floor_lateral(&self, floor: usize) -> f32 {
        self.lateral_low
            + (self.lateral_high - self.lateral_low) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32
    }

    /// Half width of the public gallery at `floor` (the terrace narrows 0.8 m
    /// per side per storey).
    pub(super) fn gallery_half_width(&self, floor: usize) -> f32 {
        77.0 - floor as f32 * 1.6
    }

    pub(super) fn to_world(&self, lateral: f32, depth: f32, y: f32) -> Vec3 {
        Vec3::new(
            self.center.x + self.right.x * lateral + self.fwd.x * depth,
            y,
            self.center.y + self.right.y * lateral + self.fwd.y * depth,
        )
    }

    /// Box bearing for the physics boxes built on this frame.  Rapier turns
    /// about +Y, so the yaw that lays a box's local +Z along [`Self::fwd`] is
    /// `atan2(fwd.x, fwd.z)`; [`Self::yaw`] is the *mesh* angle, whose
    /// `fwd = (sin, −cos)` mirrors a box by twice the yaw.
    pub(super) fn bearing(&self) -> f32 {
        self.fwd.x.atan2(self.fwd.y)
    }
}

pub(super) fn hongyadong_frame() -> Option<HongyadongFrame> {
    let (low_road, high_road) = hongyadong_road_levels()?;
    let yaw = -0.351_f32;
    let (sy, cy) = yaw.sin_cos();
    let fwd = Vec2::new(sy, -cy);
    Some(HongyadongFrame {
        center: HONGYADONG_CENTER,
        right: Vec2::new(-fwd.y, fwd.x),
        fwd,
        yaw,
        y_low: low_road.pos.y + 0.12,
        y_high: high_road.pos.y + 0.12,
        front_low: low_road.depth - 6.5,
        front_high: high_road.depth - 6.5,
        lateral_low: low_road.lateral,
        lateral_high: high_road.lateral,
    })
}

pub(super) fn push_hongyadong_triangle(
    out: &mut CpuMesh,
    corners: [Vec3; 3],
    normal: Vec3,
    tangent: Vec3,
) {
    let base = out.verts.len() as u32;
    let n = normal.normalize_or_zero();
    let t = tangent.normalize_or_zero();
    let uv = [
        [0.0, 0.0],
        [corners[1].distance(corners[0]), 0.0],
        [corners[2].distance(corners[0]), 1.0],
    ];
    for (pos, uv) in corners.iter().copied().zip(uv) {
        out.verts.push(Vertex {
            pos: pos.to_array(),
            normal: n.to_array(),
            uv,
            tangent: [t.x, t.y, t.z, 1.0],
        });
    }
    let face = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
    if face.dot(n) < 0.0 {
        out.indices.extend_from_slice(&[base, base + 2, base + 1]);
    } else {
        out.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
}

pub(super) fn push_hongyadong_roof(
    out: &mut CpuMesh,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    r0: f32,
    r1: f32,
    f0: f32,
    f1: f32,
    eave_y: f32,
    peak_h: f32,
) {
    let point = |r: f32, f: f32, y: f32| {
        Vec3::new(
            center.x + right.x * r + fwd.x * f,
            y,
            center.y + right.y * r + fwd.y * f,
        )
    };
    let ridge_f = (f0 + f1) * 0.5;
    let span = r1 - r0;
    let segments = ((span / 3.5).ceil() as usize).clamp(2, 64);
    for segment in 0..segments {
        let ra = r0 + span * segment as f32 / segments as f32;
        let rb = r0 + span * (segment + 1) as f32 / segments as f32;
        let upturn = |r: f32| {
            let t = ((r - r0).min(r1 - r) / 2.8).clamp(0.0, 1.0);
            (1.0 - t * t * (3.0 - 2.0 * t)) * 1.30
        };
        let ya = eave_y + upturn(ra);
        let yb = eave_y + upturn(rb);
        let ridge_a = eave_y + peak_h + upturn(ra) * 0.25;
        let ridge_b = eave_y + peak_h + upturn(rb) * 0.25;
        let tangent = Vec3::new(right.x, 0.0, right.y);
        push_uv_quad(
            out,
            [
                (point(ra, f1, ya), [0.0, 1.0]),
                (point(rb, f1, yb), [span / segments as f32, 1.0]),
                (point(rb, ridge_f, ridge_b), [span / segments as f32, 0.0]),
                (point(ra, ridge_f, ridge_a), [0.0, 0.0]),
            ],
            Vec3::new(fwd.x * peak_h, (f1 - ridge_f).abs(), fwd.y * peak_h),
            tangent,
        );
        push_uv_quad(
            out,
            [
                (point(ra, ridge_f, ridge_a), [0.0, 0.0]),
                (point(rb, ridge_f, ridge_b), [span / segments as f32, 0.0]),
                (point(rb, f0, yb), [span / segments as f32, 1.0]),
                (point(ra, f0, ya), [0.0, 1.0]),
            ],
            Vec3::new(-fwd.x * peak_h, (ridge_f - f0).abs(), -fwd.y * peak_h),
            tangent,
        );
    }
    for (r, normal) in [
        (r0, Vec3::new(-right.x, 0.0, -right.y)),
        (r1, Vec3::new(right.x, 0.0, right.y)),
    ] {
        push_hongyadong_triangle(
            out,
            [
                point(r, f0, eave_y),
                point(r, f1, eave_y),
                point(r, ridge_f, eave_y + peak_h),
            ],
            normal,
            Vec3::new(fwd.x, 0.0, fwd.y),
        );
    }
    push_local_box(
        out,
        center,
        right,
        fwd,
        r0 - 0.18,
        r1 + 0.18,
        ridge_f - 0.32,
        ridge_f + 0.32,
        eave_y + peak_h - 0.14,
        eave_y + peak_h + 0.14,
        1.0,
    );
}

// Disabled pre-remodel prototype retained temporarily for geometry comparison.
#[cfg(any())]
#[allow(dead_code)]
pub(super) fn hongyadong_complex_legacy() -> Vec<PropMesh> {
    let center = Vec2::new(544.84, 147.37);
    let yaw = -0.351_f32;
    let (sy, cy) = yaw.sin_cos();
    // Point `fwd` NORTH (negative Z) outward toward Jiabin Rd / Jialing River!
    let fwd = Vec2::new(sy, -cy);
    let right = Vec2::new(-fwd.y, fwd.x);

    let low_pt = center + fwd * 28.0;
    let high_pt = center - fwd * 28.0;
    let y_low = terrain_y(low_pt.x, low_pt.y).min(34.0);
    let y_high = terrain_y(high_pt.x, high_pt.y).max(y_low + 42.0);
    let total_h = (y_high - y_low).clamp(40.0, 62.0);
    let floors = 12usize;
    let fh = total_h / floors as f32;

    let mut timber = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut roof = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut warm_win = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut neon_edge = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut lanterns = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // Helper: emit a pitched tiled roof cap with glowing red-orange neon eave strips
    // around all 4 overhanging edges + ridge line.
    let mut push_pavilion_roof = |r0: f32, r1: f32, f0: f32, f1: f32, y_eave: f32, peak_h: f32| {
        let ov = 1.25f32;
        let rr0 = r0 - ov;
        let rr1 = r1 + ov;
        let ff0 = f0 - ov;
        let ff1 = f1 + ov;
        // Tiered dark-slate roof body
        let tiers = 3usize;
        for t in 0..tiers {
            let frac = t as f32 / tiers as f32;
            let inset_f = frac * ((ff1 - ff0) * 0.34);
            let inset_r = frac * 0.55;
            let yt0 = y_eave + frac * peak_h;
            let yt1 = yt0 + (peak_h / tiers as f32) * 1.15;
            push_local_box(
                &mut roof,
                center,
                right,
                fwd,
                rr0 + inset_r,
                rr1 - inset_r,
                ff0 + inset_f,
                ff1 - inset_f,
                yt0,
                yt1,
                2.5,
            );
        }
        // Signature glowing NEON RED-ORANGE roof-edge outline strips (front, sides & ridge)
        push_local_box(
            &mut neon_edge,
            center,
            right,
            fwd,
            rr0 - 0.08,
            rr1 + 0.08,
            ff1 - 0.14,
            ff1 + 0.12,
            y_eave - 0.04,
            y_eave + 0.22,
            2.0,
        );
        push_local_box(
            &mut neon_edge,
            center,
            right,
            fwd,
            rr0 - 0.08,
            rr1 + 0.08,
            ff0 - 0.12,
            ff0 + 0.14,
            y_eave - 0.04,
            y_eave + 0.22,
            2.0,
        );
        for side_r in [rr0, rr1] {
            push_local_box(
                &mut neon_edge,
                center,
                right,
                fwd,
                side_r - 0.10,
                side_r + 0.10,
                ff0,
                ff1,
                y_eave - 0.04,
                y_eave + 0.22,
                2.0,
            );
        }
        // Ridge glow strip
        let fm = (ff0 + ff1) * 0.5;
        push_local_box(
            &mut neon_edge,
            center,
            right,
            fwd,
            rr0 + 0.55,
            rr1 - 0.55,
            fm - 0.12,
            fm + 0.12,
            y_eave + peak_h,
            y_eave + peak_h + 0.24,
            2.0,
        );
        // Hanging glowing crimson lanterns along the front gallery eave
        let span = (r1 - r0).max(4.0);
        let count = ((span / 3.2).round() as usize).clamp(2, 12);
        for i in 0..count {
            let lr = r0 + (i as f32 + 0.5) * (span / count as f32);
            push_local_box(
                &mut lanterns,
                center,
                right,
                fwd,
                lr - 0.24,
                lr + 0.24,
                ff1 - 0.55,
                ff1 - 0.08,
                y_eave - 0.78,
                y_eave - 0.12,
                1.0,
            );
        }
    };

    // Solid cliffside core backing connecting Jiabin Rd to the upper road
    push_local_box(
        &mut timber,
        center,
        right,
        fwd,
        -86.0,
        86.0,
        -32.0,
        -2.0,
        y_low - 6.0,
        y_high + 1.5,
        4.0,
    );

    // 7 staggered vertical bay clusters spanning ~168 m along Jiabin Rd,
    // each stacked into 3–4 stepped 吊脚楼 pavilion tiers across all 12 stories!
    let bay_defs: &[(f32, f32, f32, usize)] = &[
        (-84.0, -58.0, 26.0, 0),
        (-60.0, -34.0, 30.0, 1),
        (-36.0, -10.0, 28.0, 2),
        (-12.0, 14.0, 32.0, 0),
        (12.0, 38.0, 27.0, 1),
        (36.0, 62.0, 31.0, 2),
        (60.0, 84.0, 26.0, 0),
    ];

    let mut balcony_neon: Vec<(f32, f32, f32, f32, f32, f32)> = Vec::new();
    for (bi, &(r0, r1, base_front, phase)) in bay_defs.iter().enumerate() {
        // 4 stacked cascading tiers of 3 floors each = 12 full stories!
        for tier in 0..4usize {
            let f_bot = tier * 3;
            let f_top = (tier + 1) * 3;
            let yt0 = y_low + f_bot as f32 * fh;
            let yt1 = y_low + f_top as f32 * fh;
            // Upper tiers step slightly back into the cliff face like real Hongyadong!
            let f_front = base_front - tier as f32 * 5.8 + ((bi + tier + phase) % 2) as f32 * 2.2;
            let f_back = f_front - 19.0;
            let tr0 = r0 + (tier % 2) as f32 * 1.4;
            let tr1 = r1 - ((tier + bi) % 2) as f32 * 1.4;

            // Main dark-brown timber bay structure
            push_local_box(
                &mut timber,
                center,
                right,
                fwd,
                tr0,
                tr1,
                f_back,
                f_front,
                if tier == 0 { y_low - 6.0 } else { yt0 - 0.3 },
                yt1,
                3.0,
            );

            // Warm golden-amber backlit carved wooden windows on every floor of this tier
            for f in f_bot..f_top {
                let wy0 = y_low + f as f32 * fh + 0.55;
                let wy1 = y_low + (f + 1) as f32 * fh - 0.45;
                let n_win = (((tr1 - tr0) / 3.8).floor() as usize).clamp(2, 8);
                let step_w = (tr1 - tr0) / n_win as f32;
                for w in 0..n_win {
                    let wr0 = tr0 + w as f32 * step_w + 0.42;
                    let wr1 = tr0 + (w + 1) as f32 * step_w - 0.42;
                    push_local_box(
                        &mut warm_win,
                        center,
                        right,
                        fwd,
                        wr0,
                        wr1,
                        f_front - 0.08,
                        f_front + 0.14,
                        wy0,
                        wy1,
                        1.5,
                    );
                }
                // Projecting wooden balcony gallery rail + subtle red-orange edge strip
                push_local_box(
                    &mut timber,
                    center,
                    right,
                    fwd,
                    tr0 - 0.35,
                    tr1 + 0.35,
                    f_front,
                    f_front + 0.95,
                    wy0 - 0.55,
                    wy0 - 0.25,
                    2.0,
                );
                if f % 2 == 1 {
                    balcony_neon.push((
                        tr0 - 0.38,
                        tr1 + 0.38,
                        f_front + 0.90,
                        f_front + 1.06,
                        wy0 - 0.52,
                        wy0 - 0.30,
                    ));
                }
            }

            // Signature upturned pitched roof + glowing neon red-orange eaves + lanterns
            push_pavilion_roof(
                tr0,
                tr1,
                f_back,
                f_front + 0.5,
                yt1 - 0.1,
                2.3 + (tier % 2) as f32 * 0.6,
            );

            // Tall timber support stilts anchoring lower riverfront bays down to Jiabin Rd
            if tier == 0 {
                let n_stilt = 4usize;
                for s in 0..n_stilt {
                    let sr = tr0 + 1.0 + s as f32 * ((tr1 - tr0 - 2.0) / (n_stilt - 1) as f32);
                    push_local_box(
                        &mut timber,
                        center,
                        right,
                        fwd,
                        sr - 0.35,
                        sr + 0.35,
                        f_front + 0.1,
                        f_front + 0.85,
                        y_low - 6.0,
                        yt1,
                        2.0,
                    );
                }
            }
        }
    }

    drop(push_pavilion_roof);
    for (r0, r1, f0, f1, y0, y1) in balcony_neon {
        push_local_box(
            &mut neon_edge,
            center,
            right,
            fwd,
            r0,
            r1,
            f0,
            f1,
            y0,
            y1,
            2.0,
        );
    }

    // Upper Floor-12 rooftop terrace neon promenade connecting to the upper cliff road
    push_local_box(
        &mut neon_edge,
        center,
        right,
        fwd,
        -84.0,
        84.0,
        12.0,
        12.35,
        y_high + 0.1,
        y_high + 0.52,
        2.0,
    );

    vec![
        // Deep weathered dark-brown Bayu timber stilt-house structures
        PropMesh::textured(
            timber,
            "cq_board_concrete",
            0.78,
            0.05,
            Vec3::new(0.24, 0.14, 0.08),
            false,
        ),
        // Dark-slate traditional pitched clay-tile roofs
        PropMesh::textured(
            roof,
            "cq_plaza_granite",
            0.72,
            0.08,
            Vec3::new(0.16, 0.14, 0.13),
            false,
        ),
        // Warm golden-amber backlit carved wooden windows
        PropMesh::textured(
            warm_win,
            "cq_lamp_enamel",
            0.22,
            0.0,
            Vec3::new(1.55, 0.94, 0.34),
            false,
        ),
        // Iconic glowing NEON RED-ORANGE roof-edge & eave outline lighting
        PropMesh::textured(
            neon_edge,
            "cq_lamp_enamel",
            0.18,
            0.0,
            Vec3::new(2.25, 0.52, 0.10),
            false,
        ),
        // Glowing crimson hanging lanterns beneath every pavilion gallery
        PropMesh::textured(
            lanterns,
            "cq_stone_cladding_red",
            0.22,
            0.0,
            Vec3::new(2.05, 0.24, 0.12),
            false,
        ),
    ]
}

pub(super) fn hongyadong_complex() -> Vec<PropMesh> {
    let Some((low_road, high_road)) = hongyadong_road_levels() else {
        return Vec::new();
    };
    let center = HONGYADONG_CENTER;
    let yaw = -0.351_f32;
    let (sy, cy) = yaw.sin_cos();
    let fwd = Vec2::new(sy, -cy);
    let right = Vec2::new(-fwd.y, fwd.x);
    let y_low = low_road.pos.y + 0.12;
    let y_high = high_road.pos.y + 0.12;
    let story_h = (y_high - y_low) / (HONGYADONG_FLOORS - 1) as f32;
    // Keep a pedestrian apron between gallery edges and the carriageway.
    let front_low = low_road.depth - 6.5;
    let front_high = high_road.depth - 6.5;

    let mut timber = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut plaster = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut cliff_rock = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut roof = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut win_amber = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut win_gold = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut win_dark = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut neon_trim = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut lanterns = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // Simple deterministic window lighting selector: ~40% warm-amber, ~30% soft-gold,
    // ~30% dark unlit recessed glazing so the 12-storey facade reads as real lit rooms.
    let pick_win = |floor: usize, bay: usize, salt: usize| -> usize {
        let h = bay
            .wrapping_mul(37)
            .wrapping_add(floor.wrapping_mul(91))
            .wrapping_add(salt.wrapping_mul(53))
            ^ bay.wrapping_mul(floor.wrapping_add(13));
        match h % 10 {
            0..=3 => 0, // warm amber
            4..=6 => 1, // soft gold
            _ => 2,     // dark unlit
        }
    };

    let floor_y =
        |floor: usize| y_low + (y_high - y_low) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32;
    let floor_front = |floor: usize| {
        front_low + (front_high - front_low) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32
    };
    let floor_lateral = |floor: usize| {
        low_road.lateral
            + (high_road.lateral - low_road.lateral) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32
    };

    for floor in 0..HONGYADONG_FLOORS {
        let y0 = floor_y(floor);
        let y1 = if floor + 1 < HONGYADONG_FLOORS {
            floor_y(floor + 1)
        } else {
            y0 + story_h
        };
        let front = floor_front(floor);
        let back = front - 17.0 - floor as f32 * 0.16;
        let lateral = floor_lateral(floor);
        let width = 154.0 - floor as f32 * 3.2;
        let r0 = lateral - width * 0.5;
        let r1 = lateral + width * 0.5;
        let wall_top = y1 - 0.48;
        let bay_count = (width / 3.35).floor() as usize;
        let bay_width = width / bay_count.max(1) as f32;

        // Every storey has a visible floor plate, a recessed back, and a
        // projecting public gallery. No single opaque box fills the cliff.
        push_local_box(
            &mut stone,
            center,
            right,
            fwd,
            r0 - 0.5,
            r1 + 0.5,
            back - 0.9,
            front + 2.65,
            y0 - 0.26,
            y0 + 0.16,
            2.0,
        );
        push_local_box(
            &mut stone,
            center,
            right,
            fwd,
            r0 + 1.0,
            r1 - 1.0,
            back - 0.22,
            back + 0.18,
            y0 + 0.16,
            wall_top,
            3.2,
        );
        // Textured cliff-rock backing mass behind the lower recessed stilt-house
        // bays (L1–L6), stepped naturally into the Jialing River rock face.
        if floor < 6 {
            let rock_depth = 6.2 - floor as f32 * 0.65;
            let rock_y0 = if floor == 0 { y0 - 4.0 } else { y0 - 0.2 };
            let rock_y1 = y1 + 0.35;
            let segs = 4usize;
            let seg_w = (width + 3.2) / segs as f32;
            for seg in 0..segs {
                let sr0 = r0 - 1.6 + seg as f32 * seg_w;
                let sr1 = sr0 + seg_w + 0.4;
                let jut = ((seg + floor * 2) % 3) as f32 * 0.55;
                push_local_box(
                    &mut cliff_rock,
                    center,
                    right,
                    fwd,
                    sr0,
                    sr1,
                    back - rock_depth - jut,
                    back - 0.20,
                    rock_y0,
                    rock_y1,
                    4.0,
                );
            }
        }

        for bay in 0..=bay_count {
            let post_r = r0 + bay as f32 * bay_width;
            let post_w = if bay == 0 || bay == bay_count {
                0.56
            } else {
                0.30
            };
            push_local_box(
                &mut timber,
                center,
                right,
                fwd,
                post_r - post_w * 0.5,
                post_r + post_w * 0.5,
                front - 0.05,
                front + 0.50,
                y0 + 0.18,
                wall_top,
                2.4,
            );
            if bay == bay_count {
                continue;
            }

            let bay0 = r0 + bay as f32 * bay_width;
            let bay1 = bay0 + bay_width;
            let center_r = (bay0 + bay1) * 0.5;
            let high_entry = floor + 1 == HONGYADONG_FLOORS
                && (center_r - high_road.lateral).abs() < bay_width * 0.65;
            let open_bay = high_entry || (bay + floor * 3) % 7 == 0;
            if !open_bay {
                push_local_box(
                    &mut plaster,
                    center,
                    right,
                    fwd,
                    bay0 + post_w * 0.5,
                    bay1 - post_w * 0.5,
                    front - 0.18,
                    front + 0.02,
                    y0 + 0.46,
                    wall_top - 0.08,
                    1.8,
                );
                let glass0 = bay0 + post_w * 0.5 + 0.22;
                let glass1 = bay1 - post_w * 0.5 - 0.22;
                let glass_y0 = y0 + 0.95;
                let glass_y1 = wall_top - 0.66;
                match pick_win(floor, bay, 0) {
                    0 => push_local_box(
                        &mut win_amber,
                        center,
                        right,
                        fwd,
                        glass0,
                        glass1,
                        front + 0.035,
                        front + 0.16,
                        glass_y0,
                        glass_y1,
                        1.0,
                    ),
                    1 => push_local_box(
                        &mut win_gold,
                        center,
                        right,
                        fwd,
                        glass0,
                        glass1,
                        front + 0.035,
                        front + 0.16,
                        glass_y0,
                        glass_y1,
                        1.0,
                    ),
                    _ => push_local_box(
                        &mut win_dark,
                        center,
                        right,
                        fwd,
                        glass0,
                        glass1,
                        front + 0.005,
                        front + 0.08,
                        glass_y0,
                        glass_y1,
                        1.0,
                    ),
                }
                for (beam_y0, beam_y1) in [
                    (glass_y0 - 0.22, glass_y0 - 0.06),
                    (glass_y1 + 0.06, glass_y1 + 0.22),
                ] {
                    push_local_box(
                        &mut timber,
                        center,
                        right,
                        fwd,
                        glass0 - 0.10,
                        glass1 + 0.10,
                        front + 0.14,
                        front + 0.38,
                        beam_y0,
                        beam_y1,
                        1.4,
                    );
                }
                let mullion_r = (glass0 + glass1) * 0.5;
                push_local_box(
                    &mut timber,
                    center,
                    right,
                    fwd,
                    mullion_r - 0.075,
                    mullion_r + 0.075,
                    front + 0.15,
                    front + 0.28,
                    glass_y0,
                    glass_y1,
                    1.0,
                );
            } else if !high_entry {
                // This bay remains an opening into the public gallery, not a
                // bright panel pasted across the door.
                push_local_box(
                    &mut timber,
                    center,
                    right,
                    fwd,
                    bay0 + 0.55,
                    bay1 - 0.55,
                    front + 0.24,
                    front + 0.42,
                    y0 + 0.22,
                    y0 + 2.25,
                    1.8,
                );
            }
            // v0.3.1 WS-P2C: projecting timber bay-window (oriel) massing on a
            // staggered rhythm across the storeys — a framed timber box with
            // sill/lintel, glazed front and a vertical glazing bar.
            if !open_bay && !high_entry && (bay + floor * 2) % 5 == 2 {
                let bw = (bay_width - 1.20).max(1.30);
                let br0 = center_r - bw * 0.5;
                let br1 = center_r + bw * 0.5;
                push_local_box(
                    &mut timber,
                    center,
                    right,
                    fwd,
                    br0,
                    br1,
                    front + 0.34,
                    front + 1.02,
                    y0 + 0.55,
                    wall_top - 0.25,
                    1.6,
                );
                for (by0, by1) in [
                    (y0 + 0.49f32, y0 + 0.64f32),
                    (wall_top - 0.37, wall_top - 0.22),
                ] {
                    push_local_box(
                        &mut timber,
                        center,
                        right,
                        fwd,
                        br0 - 0.09,
                        br1 + 0.09,
                        front + 0.34,
                        front + 1.09,
                        by0,
                        by1,
                        1.2,
                    );
                }
                match pick_win(floor, bay, 1) {
                    0 => push_local_box(
                        &mut win_amber,
                        center,
                        right,
                        fwd,
                        br0 + 0.12,
                        br1 - 0.12,
                        front + 1.02,
                        front + 1.10,
                        y0 + 0.80,
                        wall_top - 0.42,
                        1.0,
                    ),
                    1 => push_local_box(
                        &mut win_gold,
                        center,
                        right,
                        fwd,
                        br0 + 0.12,
                        br1 - 0.12,
                        front + 1.02,
                        front + 1.10,
                        y0 + 0.80,
                        wall_top - 0.42,
                        1.0,
                    ),
                    _ => push_local_box(
                        &mut win_dark,
                        center,
                        right,
                        fwd,
                        br0 + 0.12,
                        br1 - 0.12,
                        front + 0.985,
                        front + 1.06,
                        y0 + 0.80,
                        wall_top - 0.42,
                        1.0,
                    ),
                }
                push_local_box(
                    &mut timber,
                    center,
                    right,
                    fwd,
                    center_r - 0.05,
                    center_r + 0.05,
                    front + 1.08,
                    front + 1.14,
                    y0 + 0.80,
                    wall_top - 0.42,
                    1.0,
                );
            }
        }

        push_local_box(
            &mut timber,
            center,
            right,
            fwd,
            r0 - 0.8,
            r1 + 0.8,
            front + 2.20,
            front + 2.55,
            y0 + 1.02,
            y0 + 1.23,
            1.6,
        );
        let rail_count = (width / 2.2).ceil() as usize;
        for post in 0..=rail_count {
            let rail_r = r0 + width * post as f32 / rail_count.max(1) as f32;
            push_local_box(
                &mut timber,
                center,
                right,
                fwd,
                rail_r - 0.055,
                rail_r + 0.055,
                front + 2.22,
                front + 2.52,
                y0 + 0.16,
                y0 + 1.08,
                1.0,
            );
            // v0.3.1 WS-P2C: a rhythmic run of small hanging lanterns under
            // the gallery rail (every third bay post).
            if post % 3 == 1 && post + 1 < rail_count {
                push_local_box(
                    &mut lanterns,
                    center,
                    right,
                    fwd,
                    rail_r - 0.11,
                    rail_r + 0.11,
                    front + 2.42,
                    front + 2.62,
                    y0 + 0.72,
                    y0 + 0.98,
                    1.0,
                );
            }
        }
        push_local_box(
            &mut timber,
            center,
            right,
            fwd,
            r0 - 0.9,
            r1 + 0.9,
            front + 2.18,
            front + 2.57,
            y0 + 1.05,
            y0 + 1.20,
            1.2,
        );

        // Four stacked pavilion groups create Hongyadong's stepped tiled
        // silhouette; intervening floor lines and galleries remain visible.
        if floor % 3 == 2 || floor + 1 == HONGYADONG_FLOORS {
            let groups = if floor + 1 == HONGYADONG_FLOORS { 3 } else { 4 };
            let group_gap = if groups == 3 { 2.0 } else { 1.4 };
            let group_width = (width - group_gap * (groups - 1) as f32) / groups as f32;
            for group in 0..groups {
                let roof_r0 = r0 + group as f32 * (group_width + group_gap);
                let roof_r1 = roof_r0 + group_width;
                // Leave a roof-free portal at the upper road connection.
                let entry_group = floor + 1 == HONGYADONG_FLOORS
                    && high_road.lateral >= roof_r0
                    && high_road.lateral <= roof_r1;
                if entry_group {
                    continue;
                }
                let roof_front = front + 3.5;
                let eave_y = y1 - 0.30;
                push_hongyadong_roof(
                    &mut roof,
                    center,
                    right,
                    fwd,
                    roof_r0 - 0.72,
                    roof_r1 + 0.72,
                    back + 0.13,
                    roof_front + 0.80,
                    eave_y,
                    3.15 + (group % 2) as f32 * 0.35,
                );
                // v0.3.1 WS-P2C: a row of carved timber eave brackets (dougong)
                // under each roof group's front overhang, plus upturned corner
                // hip finials at both roof ends.
                let bracket_n = (((roof_r1 - roof_r0) / 2.6).floor() as usize).clamp(2, 8);
                for b in 0..=bracket_n {
                    let br = roof_r0 + (roof_r1 - roof_r0) * b as f32 / bracket_n.max(1) as f32;
                    push_local_box(
                        &mut timber,
                        center,
                        right,
                        fwd,
                        br - 0.11,
                        br + 0.11,
                        roof_front - 0.30,
                        roof_front + 0.42,
                        eave_y - 0.52,
                        eave_y - 0.30,
                        1.0,
                    );
                }
                for (cr0, cr1) in [
                    (roof_r0 - 0.72, roof_r0 - 0.36),
                    (roof_r1 + 0.36, roof_r1 + 0.72),
                ] {
                    push_local_box(
                        &mut roof,
                        center,
                        right,
                        fwd,
                        cr0,
                        cr1,
                        roof_front + 0.45,
                        roof_front + 1.02,
                        eave_y,
                        eave_y + 0.52,
                        2.0,
                    );
                }
                // Flush red-orange roof-edge neon trim following the upturned eave
                // profile so there are zero floating gaps at the pavilion corners.
                let trim_r0 = roof_r0 - 0.72;
                let trim_r1 = roof_r1 + 0.72;
                let trim_span = trim_r1 - trim_r0;
                let trim_segs = ((trim_span / 3.5).ceil() as usize).clamp(2, 64);
                let upturn = |r: f32| {
                    let t = ((r - trim_r0).min(trim_r1 - r) / 2.8).clamp(0.0, 1.0);
                    (1.0 - t * t * (3.0 - 2.0 * t)) * 1.30
                };
                for seg in 0..trim_segs {
                    let sa = trim_r0 + trim_span * seg as f32 / trim_segs as f32;
                    let sb = trim_r0 + trim_span * (seg + 1) as f32 / trim_segs as f32;
                    let sm = (sa + sb) * 0.5;
                    let ty = eave_y + upturn(sm);
                    push_local_box(
                        &mut neon_trim,
                        center,
                        right,
                        fwd,
                        sa,
                        sb,
                        roof_front + 0.68,
                        roof_front + 0.84,
                        ty - 0.13,
                        ty + 0.03,
                        1.0,
                    );
                }
                // Flush side eave trim along left and right roof edges.
                for (sr0, sr1) in [(trim_r0, trim_r0 + 0.16), (trim_r1 - 0.16, trim_r1)] {
                    push_local_box(
                        &mut neon_trim,
                        center,
                        right,
                        fwd,
                        sr0,
                        sr1,
                        back + 0.13,
                        roof_front + 0.80,
                        eave_y - 0.12,
                        eave_y + 0.03,
                        1.0,
                    );
                }
                if group == 0 || group + 1 == groups {
                    let lamp_r = (roof_r0 + roof_r1) * 0.5;
                    push_local_box(
                        &mut lanterns,
                        center,
                        right,
                        fwd,
                        lamp_r - 0.18,
                        lamp_r + 0.18,
                        roof_front - 0.23,
                        roof_front + 0.02,
                        eave_y - 0.68,
                        eave_y - 0.18,
                        1.0,
                    );
                }
            }
        } else {
            // Intervening floor eave beam with flush red-orange edge trim.
            push_local_box(
                &mut timber,
                center,
                right,
                fwd,
                r0 - 0.45,
                r1 + 0.45,
                front + 2.08,
                front + 2.35,
                y1 - 0.48,
                y1 - 0.24,
                1.8,
            );
            push_local_box(
                &mut neon_trim,
                center,
                right,
                fwd,
                r0 - 0.45,
                r1 + 0.45,
                front + 2.28,
                front + 2.37,
                y1 - 0.42,
                y1 - 0.28,
                1.2,
            );
        }

        // Original lantern/sign accents appear only on selected tiers.
        if floor == 0 || floor == 3 || floor == 6 || floor == 9 {
            let sign_r = r0 + width * 0.34;
            push_local_box(
                &mut lanterns,
                center,
                right,
                fwd,
                sign_r - 2.1,
                sign_r + 2.1,
                front + 2.32,
                front + 2.43,
                y0 + 1.72,
                y0 + 2.58,
                1.0,
            );
        }
    }

    // Public aprons meet each carriageway outside its centreline. The upper
    // apron is the level-12 landing; the lower one opens the Jiabin frontage.
    push_local_box(
        &mut stone,
        center,
        right,
        fwd,
        low_road.lateral - 11.0,
        low_road.lateral + 11.0,
        front_low + 2.65,
        low_road.depth - 0.45,
        y_low - 0.06,
        y_low + 0.08,
        1.0,
    );
    push_local_box(
        &mut stone,
        center,
        right,
        fwd,
        high_road.lateral - 11.0,
        high_road.lateral + 11.0,
        front_high + 2.65,
        high_road.depth - 0.45,
        y_high - 0.06,
        y_high + 0.08,
        1.0,
    );

    // Exterior flights trace the storey setbacks and join each gallery landing.
    for side in [-1.0f32, 1.0] {
        for floor in 0..HONGYADONG_FLOORS - 1 {
            let y0 = floor_y(floor) + 0.16;
            let y1 = floor_y(floor + 1) + 0.16;
            let r0 = floor_lateral(floor) + side * (77.0 - floor as f32 * 1.5);
            let r1 = floor_lateral(floor + 1) + side * (77.0 - (floor + 1) as f32 * 1.5);
            // Flights hang off the *outer* edge of each terrace (0.1 m inside
            // the 2.65 m gallery band).  At +1.7 m the head sat under the slab
            // above, so the first metre of every flight was buried and the walk
            // stepped down 0.30 m onto it.
            let f0 = floor_front(floor) + 2.55;
            let f1 = floor_front(floor + 1) + 2.55;
            let planar = Vec2::new(r1 - r0, f1 - f0);
            let rise = y1 - y0;
            let steps = ((rise / 0.165).ceil() as usize).max(1);
            let tread_depth = (planar.length() / steps as f32).max(0.22);
            let across = Vec2::new(-planar.y, planar.x).normalize_or_zero() * 0.82;
            let world = |p: Vec2, side: f32, y: f32| {
                let p = p + across * side;
                Vec3::new(
                    center.x + right.x * p.x + fwd.x * p.y,
                    y,
                    center.y + right.y * p.x + fwd.y * p.y,
                )
            };
            for step in 0..steps {
                let a = step as f32 / steps as f32;
                let b = (step + 1) as f32 / steps as f32;
                let tread_y = y0 + rise * b;
                let p0 = Vec2::new(r0, f0).lerp(Vec2::new(r1, f1), a);
                let p1 = Vec2::new(r0, f0).lerp(Vec2::new(r1, f1), b);
                push_uv_quad(
                    &mut stone,
                    [
                        (world(p0, -1.0, tread_y), [0.0, 0.0]),
                        (world(p0, 1.0, tread_y), [1.0, 0.0]),
                        (world(p1, 1.0, tread_y), [1.0, tread_depth]),
                        (world(p1, -1.0, tread_y), [0.0, tread_depth]),
                    ],
                    Vec3::Y,
                    Vec3::new(right.x, 0.0, right.y),
                );
                if step % 6 == 0 || step + 1 == steps {
                    for edge in [-1.0f32, 1.0] {
                        let p = p1 + across * edge;
                        push_local_box(
                            &mut timber,
                            center,
                            right,
                            fwd,
                            p.x - 0.07,
                            p.x + 0.07,
                            p.y - 0.07,
                            p.y + 0.07,
                            tread_y,
                            tread_y + 0.92,
                            1.0,
                        );
                    }
                }
            }
            let landing = Vec2::new(r1, f1);
            push_local_box(
                &mut stone,
                center,
                right,
                fwd,
                landing.x - 1.3,
                landing.x + 1.3,
                landing.y - 1.1,
                landing.y + 1.8,
                y1 - 0.16,
                y1,
                1.5,
            );
        }
    }

    vec![
        PropMesh::textured(
            timber,
            "cq_painted_metal",
            0.76,
            0.08,
            Vec3::new(0.68, 0.27, 0.13),
            false,
        ),
        PropMesh::textured(
            plaster,
            "cq_fv_mixed_render_warm",
            0.84,
            0.0,
            Vec3::new(0.88, 0.68, 0.46),
            false,
        ),
        // v0.3.1 WS-P0F: the stepped plaza stone (floor plates, galleries,
        // approach aprons, exterior flights and landings) binds the Wave-0
        // `granite_pavers_herringbone` ground set (0.3 x 0.15 m pavers, 2.4 m
        // tile) so the whole stack reads as real stone instead of board
        // concrete.
        PropMesh::textured(
            stone,
            archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
            0.82,
            0.0,
            Vec3::new(0.52, 0.47, 0.39),
            false,
        ),
        PropMesh::textured(
            cliff_rock,
            "cq_fv_pier_stone_dark",
            0.90,
            0.0,
            Vec3::new(0.46, 0.43, 0.40),
            false,
        ),
        PropMesh::textured(
            roof,
            "cq_fv_mixed_tile_cream",
            0.82,
            0.0,
            Vec3::new(0.40, 0.29, 0.22),
            false,
        ),
        // Warm-amber lit windows: practical-bulb HDR tint (min > 1.4) stays
        // restrained by day and glows warmly at dusk/night.
        PropMesh::textured(
            win_amber,
            "cq_lamp_enamel",
            0.24,
            0.0,
            Vec3::new(3.65, 2.55, 1.62),
            false,
        ),
        // Soft-gold lit windows for multi-room variation.
        PropMesh::textured(
            win_gold,
            "cq_lamp_enamel",
            0.24,
            0.0,
            Vec3::new(3.25, 2.72, 1.85),
            false,
        ),
        // Unlit recessed window glazing for contrast against lit rooms.
        PropMesh::textured(
            win_dark,
            "cq_lamp_enamel",
            0.14,
            0.35,
            Vec3::new(0.16, 0.14, 0.13),
            false,
        ),
        // Flush red-orange roof-edge neon trim (practical-bulb HDR tint, min > 1.4).
        PropMesh::textured(
            neon_trim,
            "cq_lamp_enamel",
            0.18,
            0.0,
            Vec3::new(4.40, 1.82, 1.44),
            false,
        ),
        // Rich red-orange hanging lanterns & signs (practical-bulb HDR tint, min > 1.4).
        PropMesh::textured(
            lanterns,
            "cq_lamp_enamel",
            0.22,
            0.0,
            Vec3::new(4.20, 1.95, 1.48),
            false,
        ),
    ]
}

/// Oriented walkable box collider for Hongyadong aprons, galleries, landings,
/// and exterior stair flights.
#[derive(Clone, Copy, Debug)]
pub struct HongyadongWalkBox {
    pub center: Vec3,
    pub half: Vec3,
    pub yaw: f32,
}

/// Returns oriented `(center, half, yaw)` walk colliders covering Hongyadong's
/// lower apron (`嘉陵江滨江路` / L1), upper apron (`沧白路` / L12), all 12 gallery
/// walkways, and both east/west exterior stair flights and landings.
pub fn hongyadong_walk_colliders() -> Vec<(Vec3, Vec3, f32)> {
    let Some((low_road, high_road)) = hongyadong_road_levels() else {
        return Vec::new();
    };
    let center = HONGYADONG_CENTER;
    let yaw = -0.351_f32;
    let (sy, cy) = yaw.sin_cos();
    let fwd = Vec2::new(sy, -cy);
    let right = Vec2::new(-fwd.y, fwd.x);
    let y_low = low_road.pos.y + 0.12;
    let y_high = high_road.pos.y + 0.12;
    let front_low = low_road.depth - 6.5;
    let front_high = high_road.depth - 6.5;

    let floor_y =
        |floor: usize| y_low + (y_high - y_low) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32;
    let floor_front = |floor: usize| {
        front_low + (front_high - front_low) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32
    };
    let floor_lateral = |floor: usize| {
        low_road.lateral
            + (high_road.lateral - low_road.lateral) * floor as f32 / (HONGYADONG_FLOORS - 1) as f32
    };

    let frame_bearing = fwd.x.atan2(fwd.y);
    let _ = yaw;
    let push_local_collider =
        |out: &mut Vec<(Vec3, Vec3, f32)>, r0: f32, r1: f32, f0: f32, f1: f32, y0: f32, y1: f32| {
            let rc = (r0 + r1) * 0.5;
            let fc = (f0 + f1) * 0.5;
            let yc = (y0 + y1) * 0.5;
            let half = Vec3::new(
                ((r1 - r0) * 0.5).max(0.05),
                ((y1 - y0) * 0.5).max(0.05),
                ((f1 - f0) * 0.5).max(0.05),
            );
            let world_center = Vec3::new(
                center.x + right.x * rc + fwd.x * fc,
                yc,
                center.y + right.y * rc + fwd.y * fc,
            );
            // Box bearing: rapier turns about +Y, so the yaw that puts the
            // box's local +Z along `fwd` is `atan2(fwd.x, fwd.z)`.  The frame
            // angle itself is a *mesh* convention (`fwd = (sin, -cos)`) and
            // mirrors the box if used here.
            out.push((world_center, half, frame_bearing));
        };

    let mut out = Vec::new();

    // Lower apron connecting Jiabin Rd (L1) to the frontage.
    push_local_collider(
        &mut out,
        low_road.lateral - 11.0,
        low_road.lateral + 11.0,
        front_low + 2.65,
        low_road.depth - 0.45,
        y_low - 0.25,
        y_low + 0.16,
    );
    // Upper apron connecting Cangbai Rd (L12) to the level-12 landing.
    push_local_collider(
        &mut out,
        high_road.lateral - 11.0,
        high_road.lateral + 11.0,
        front_high + 2.65,
        high_road.depth - 0.45,
        y_high - 0.25,
        y_high + 0.16,
    );

    // Public gallery floor slabs across all 12 storeys.
    for floor in 0..HONGYADONG_FLOORS {
        let y0 = floor_y(floor);
        let front = floor_front(floor);
        let lateral = floor_lateral(floor);
        let width = 154.0 - floor as f32 * 3.2;
        let r0 = lateral - width * 0.5;
        let r1 = lateral + width * 0.5;
        push_local_collider(
            &mut out,
            r0 - 0.5,
            r1 + 0.5,
            front,
            front + 2.65,
            y0 - 0.26,
            y0 + 0.16,
        );
    }

    // West & east exterior stair flights and landings connecting L1 <-> L12.
    for side in [-1.0f32, 1.0] {
        for floor in 0..HONGYADONG_FLOORS - 1 {
            let y0 = floor_y(floor) + 0.16;
            let y1 = floor_y(floor + 1) + 0.16;
            let r0 = floor_lateral(floor) + side * (77.0 - floor as f32 * 1.5);
            let r1 = floor_lateral(floor + 1) + side * (77.0 - (floor + 1) as f32 * 1.5);
            // Flights hang off the *outer* edge of each terrace (0.1 m inside
            // the 2.65 m gallery band).  At +1.7 m the head sat under the slab
            // above, so the first metre of every flight was buried and the walk
            // stepped down 0.30 m onto it.
            let f0 = floor_front(floor) + 2.55;
            let f1 = floor_front(floor + 1) + 2.55;
            let planar = Vec2::new(r1 - r0, f1 - f0);
            let rise = y1 - y0;
            // One collider step per *visible* tread (0.165 m riser, the mesh
            // above), so the box the player stands on is the stone they see.
            // At 0.28 m the collider ran 0.11 m proud of the flight, which read
            // as a floating player on every landing (v0.4.1 §2.5).
            let steps = ((rise / 0.165).ceil() as usize).max(1);
            let step_len = (planar.length() / steps as f32).max(0.24);
            let flight_dir = planar.normalize_or_zero();
            let flight_world_dir = right * flight_dir.x + fwd * flight_dir.y;
            let flight_yaw = flight_world_dir.x.atan2(flight_world_dir.y);
            for step in 0..steps {
                let a = step as f32 / steps as f32;
                let b = (step + 1) as f32 / steps as f32;
                let t = (a + b) * 0.5;
                let p = Vec2::new(r0, f0).lerp(Vec2::new(r1, f1), t);
                let tread_y = y0 + rise * b;
                let world_center = Vec3::new(
                    center.x + right.x * p.x + fwd.x * p.y,
                    tread_y - 0.14,
                    center.y + right.y * p.x + fwd.y * p.y,
                );
                let half = Vec3::new(0.82, 0.14, step_len * 0.55);
                out.push((world_center, half, flight_yaw));
            }
            // Head landing: bridges the 0.6 m lateral step from the flight head
            // to the gallery above, but it must not overhang the flight.  A
            // landing centred on `f1` reached 1.45 m down the flight at the
            // *upper* level, so a player walking down fell 0.65 m onto the
            // fourth tread.  It now stops 0.10 m past the head, which is still
            // inside the gallery band above (`front .. front + 2.65`).
            let landing = Vec2::new(r1, f1);
            push_local_collider(
                &mut out,
                landing.x - 1.3,
                landing.x + 1.3,
                landing.y - 1.8,
                landing.y + 0.10,
                y1 - 0.30,
                y1,
            );
        }
    }

    out
}
