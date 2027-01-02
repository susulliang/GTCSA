//! Plaza paving, street furniture, accents & facade dressing.

use super::*;

/// The outer 2.4 m of the square takes the darkest granite border course.
pub(super) const PAVING_BORDER_M: f32 = 2.4;

/// Clips a convex XZ polygon against an axis-aligned rectangle.
///
/// Boundary slabs are cut by the plaza edge and the court opening, so the
/// paving reads as a stone field laid into the deck instead of a floating
/// rectangle that stops short of the kerb.
pub(super) fn clip_poly_xz(poly: &[Vec2], x0: f32, x1: f32, z0: f32, z1: f32) -> Option<Vec<Vec2>> {
    let mut out = poly.to_vec();
    for (axis, bound, keep_above) in [
        (0u8, x0, true),
        (0, x1, false),
        (1, z0, true),
        (1, z1, false),
    ] {
        if out.is_empty() {
            return None;
        }
        let at = |p: Vec2| if axis == 0 { p.x } else { p.y };
        let inside = |v: f32| {
            if keep_above {
                v >= bound - 1e-5
            } else {
                v <= bound + 1e-5
            }
        };
        let mut next = Vec::with_capacity(out.len() + 2);
        for i in 0..out.len() {
            let a = out[i];
            let b = out[(i + 1) % out.len()];
            let (pa, pb) = (at(a), at(b));
            if inside(pa) {
                next.push(a);
            }
            if inside(pa) != inside(pb) {
                let t = (bound - pa) / (pb - pa);
                next.push(a + (b - a) * t);
            }
        }
        out = next;
    }
    (out.len() >= 3).then_some(out)
}

/// Fan-triangulates a convex XZ polygon with an upward normal.
pub(super) fn push_poly_xz(out: &mut CpuMesh, poly: &[Vec2], y: f32) {
    let base = out.verts.len() as u32;
    for p in poly {
        out.verts
            .push(monument_vertex(Vec3::new(p.x, y, p.y), Vec3::Y));
    }
    for k in 1..poly.len() as u32 - 1 {
        out.indices
            .extend_from_slice(&[base, base + k, base + k + 1]);
    }
}

/// Large stone-slab paving for the 解放碑 deck, in three granite tones.
///
/// The old plaza drew two families of 0.44 m diagonal strips on a flat deck,
/// which read as painted tiles. This lays a real slab field: 2.2 x 1.4 m
/// granite in a running bond, 45 mm open joints over the deck plate, a darker
/// band every fifth course and a border course at the square edge. The sunken
/// 国泰 court opening is skipped so no slab floats over the -6 m pit.
pub fn paving_parts(ground: f32) -> Vec<PropMesh> {
    // Lift cleanly above `plaza_zone_parts`'s uniform field (`+0.034`) while
    // staying below the monument planted ring (`+0.076`) so the patterned
    // Jiefangbei ceramic tile grid covers the entire walkable plaza out to the
    // surrounding roads.
    let deck = ground + PLAZA_PAVEMENT_LIFT_M + 0.046;
    let mut light = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut course = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut border = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let (x0, x1) = (
        MONUMENT_X - PLAZA_SIZE_X_M * 0.5,
        MONUMENT_X + PLAZA_SIZE_X_M * 0.5,
    );
    let (z0, z1) = (
        MONUMENT_Z - PLAZA_SIZE_Z_M * 0.5,
        MONUMENT_Z + PLAZA_SIZE_Z_M * 0.5,
    );
    // Extend the patterned ceramic floor right out to the perimeter road curbs.
    let inset = 0.04;
    let (ix0, ix1, iz0, iz1) = (x0 + inset, x1 - inset, z0 + inset, z1 - inset);
    let angle = STREET_CROSS_ROTATION_DEG.to_radians();
    let u = Vec2::new(angle.cos(), angle.sin());
    let v = Vec2::new(-angle.sin(), angle.cos());
    let centre = Vec2::new(MONUMENT_X, MONUMENT_Z);
    // The grid has to cover the plaza's footprint in its own rotated frame.
    let half_u = (PLAZA_SIZE_X_M * u.x.abs() + PLAZA_SIZE_Z_M * u.y.abs()) * 0.5;
    let half_v = (PLAZA_SIZE_X_M * v.x.abs() + PLAZA_SIZE_Z_M * v.y.abs()) * 0.5;
    let nu = (half_u / PAVING_SLAB_U_M).ceil() as i32 + 1;
    let nv = (half_v / PAVING_SLAB_V_M).ceil() as i32 + 1;
    let hu = (PAVING_SLAB_U_M - PAVING_JOINT_M) * 0.5;
    let hv = (PAVING_SLAB_V_M - PAVING_JOINT_M) * 0.5;
    // A slab whose centre is this close to the court opening would overhang it.
    let pit_clear = 1.5;
    for iv in -nv..=nv {
        // Tight square granite grid (Photo 2) with crisp dark charcoal-slate
        // concentric square inset bands framing the monument plaza.
        for iu in -nu..=nu {
            let c = centre + u * (iu as f32 * PAVING_SLAB_U_M) + v * (iv as f32 * PAVING_SLAB_V_M);
            if (PIT_X0 - pit_clear..=PIT_X1 + pit_clear).contains(&c.x)
                && (PIT_Z0 - pit_clear..=PIT_Z1 + pit_clear).contains(&c.y)
            {
                continue;
            }
            // Skip granite paver slabs over the open circular Apple Store
            // stairwell well so the spiral glass staircase opens straight down
            // to the underground flagship store.
            if c.distance(Vec2::new(APPLE_X, APPLE_Z)) < APPLE_WELL_R_M + 1.4 {
                continue;
            }
            // Skip granite paver slabs over any Line 1 MTR subway stairwell opening.
            if crate::subway_line1::inside_entrance_well(c.x, c.y, 3.4) {
                continue;
            }
            // The monument's granite base covers its own footprint; no point
            // laying slabs under it.
            if c.distance(centre) < 4.4 {
                continue;
            }
            let corners = [
                c + u * -hu + v * -hv,
                c + u * hu + v * -hv,
                c + u * hu + v * hv,
                c + u * -hu + v * hv,
            ];
            let Some(poly) = clip_poly_xz(&corners, ix0, ix1, iz0, iz1) else {
                continue;
            };
            let on_border = c.x < ix0 + PAVING_BORDER_M
                || c.x > ix1 - PAVING_BORDER_M
                || c.y < iz0 + PAVING_BORDER_M
                || c.y > iz1 - PAVING_BORDER_M;
            let ring_cheb = iu.abs().max(iv.abs());
            let on_concentric_band =
                ring_cheb == 13 || ring_cheb == 23 || ring_cheb == 33 || ring_cheb == 43;
            let on_u_band = iu.rem_euclid(PAVING_BAND_EVERY) == 0;
            let on_v_band = iv.rem_euclid(PAVING_BAND_EVERY) == 0;
            let on_corner_node = on_u_band && on_v_band;
            let target = if on_border || on_concentric_band || on_corner_node {
                &mut border
            } else if on_u_band || on_v_band {
                &mut course
            } else {
                &mut light
            };
            push_poly_xz(target, &poly, deck);
        }
    }
    let mut out = Vec::new();
    // Rustic glazed ceramic tile calibration: semi-gloss satin roughness
    // (0.20–0.28) catches warm streetlight pools and screen-space reflections
    // without turning into a wet mirror.
    for (mut mesh, tint, rough, metal) in [
        (light, Vec3::new(0.44, 0.45, 0.46), 0.28f32, 0.04f32),
        (course, Vec3::new(0.18, 0.21, 0.23), 0.22, 0.06),
        (border, Vec3::new(0.11, 0.13, 0.15), 0.20, 0.08),
    ] {
        repair_winding(&mut mesh);
        reproject_uvs(&mut mesh, 0.85);
        out.push(
            PropMesh::textured(mesh, "cq_monument_granite", rough, metal, tint, false).no_shadow(),
        );
    }
    out
}

// ---------------------------------------------------------------------------
// 街灯 — multi-bell chandelier street lamps
// ---------------------------------------------------------------------------

/// Overall lamp height above the deck: the finial tip clears the player's head
/// by two and a half body lengths, matching the photo's posts.
pub const LAMP_HEIGHT_M: f32 = 4.55;
/// Bell shades per post: four on the curved arms plus the crown bell.
pub const LAMP_BELLS_PER_POST: usize = 5;
/// Lamps on the ring around the monument, and the ring radius in metres.
pub const LAMP_COUNT: usize = 8;
pub const LAMP_RING_R_M: f32 = 27.0;
/// Radius of the four-arm chandelier ring at the arm tips.
pub(super) const LAMP_ARM_REACH_M: f32 = 0.92;

/// Warm frosted-glass tint shared by every lamp lens (the chandelier bells and
/// the single-arm road-lamp heads).
///
/// `pbr.wgsl` uses the tint as both albedo gain and emissive source:
/// `emissive = max(tint - 1.4, 0) * albedo * day_scale`. The blue channel stays
/// just above the 1.4 practical-bulb threshold so the existing daylight dimming
/// still recognises the globes as lamps. The emissive headroom is
/// `(0.80, 0.45, 0.12)` — a warm amber glass, not a white 1,1,1 disc — and its
/// luminance stays below the 0.92 bloom threshold and the 1.8 soft knee in
/// `inc/emissive.wgsl`, so the shade keeps a visible silhouette instead of
/// clipping to a flat white disc.
pub const LAMP_GLASS_TINT: Vec3 = Vec3::new(2.20, 1.85, 1.52);

/// Amber LED media-wall tint. Previously 3.05/2.35/1.55, which pushed the
/// 24 x 12 m podium screen into a clipped white board; 2.15 max keeps the
/// panel a lit warm screen (emissive headroom 0.75, below the soft knee).
pub const LED_AMBER_TINT: Vec3 = Vec3::new(2.15, 1.80, 1.45);

/// Red LED media-wall tint, calibrated like [`LED_AMBER_TINT`] (previously
/// 3.05/1.65/1.55).
pub const LED_RED_TINT: Vec3 = Vec3::new(2.15, 1.52, 1.45);

/// Warm point-light calibration for the plaza chandelier lamps.
pub const CHANDELIER_LAMP_LIGHT_COLOR: Vec3 = Vec3::new(1.0, 0.70, 0.40);
pub const CHANDELIER_LAMP_LIGHT_RADIUS_M: f32 = 11.0;
pub const CHANDELIER_LAMP_LIGHT_INTENSITY: f32 = 6.2;
/// Warm point-light calibration for the single-arm road lamps.
pub const ROAD_LAMP_LIGHT_COLOR: Vec3 = Vec3::new(1.0, 0.76, 0.48);
pub const ROAD_LAMP_LIGHT_RADIUS_M: f32 = 20.0;
pub const ROAD_LAMP_LIGHT_INTENSITY: f32 = 5.4;

/// Single-arm municipal road lamp sites: `(offset_x, offset_z, yaw)` in metres
/// relative to the monument centre. Shared by geometry and light anchors so
/// the two never drift apart.
const ROAD_LAMP_SITES: [(f32, f32, f32); 8] = [
    (-10.5, 34.0, 0.0),
    (10.5, 34.0, std::f32::consts::PI),
    (-10.5, -34.0, 0.0),
    (10.5, -34.0, std::f32::consts::PI),
    (-36.0, -10.5, std::f32::consts::FRAC_PI_2),
    (-36.0, 10.5, -std::f32::consts::FRAC_PI_2),
    (36.0, -10.5, std::f32::consts::FRAC_PI_2),
    (36.0, 10.5, -std::f32::consts::FRAC_PI_2),
];

/// Chandelier lamp positions on the monument ring, at their base height.
fn chandelier_lamp_sites(ground: f32) -> Vec<Vec3> {
    use std::f32::consts::TAU;
    let mut sites = Vec::new();
    for k in 0..LAMP_COUNT {
        let a = TAU * k as f32 / LAMP_COUNT as f32 + TAU / 16.0;
        let lx = MONUMENT_X + a.cos() * LAMP_RING_R_M;
        let lz = MONUMENT_Z + a.sin() * LAMP_RING_R_M;
        // Skip the lamp that would stand inside the GuoTai Mall entrance pavilion.
        if lx >= PIT_X0 - 1.5 && lx <= PIT_X1 + 1.5 && lz >= PIT_Z0 - 1.5 && lz <= PIT_Z1 + 2.5 {
            continue;
        }
        sites.push(Vec3::new(lx, ground, lz));
    }
    sites
}

/// One lamp's local-light anchor: where the pool originates, its warm colour,
/// falloff radius and intensity (the same units `engine_render::LocalLightGpu`
/// expects).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LampLightAnchor {
    pub position: Vec3,
    pub color: Vec3,
    pub radius: f32,
    pub intensity: f32,
}

/// Local-light anchors for every built plaza lamp (chandelier bells plus the
/// single-arm road lamps), given the plaza deck height. Kept engine-agnostic so
/// tests can verify the calibration without a GPU.
pub fn lamp_light_anchors(ground: f32) -> Vec<LampLightAnchor> {
    let mut anchors = Vec::new();
    // Chandelier lamps: one pool per post, centred on the crown bell above the
    // four arm bells (~3.7 m above the deck).
    for site in chandelier_lamp_sites(ground) {
        anchors.push(LampLightAnchor {
            position: Vec3::new(site.x, site.y + 3.72, site.z),
            color: CHANDELIER_LAMP_LIGHT_COLOR,
            radius: CHANDELIER_LAMP_LIGHT_RADIUS_M,
            intensity: CHANDELIER_LAMP_LIGHT_INTENSITY,
        });
    }
    // Road lamps: pool under the arm tip where the lens box sits.
    for &(lx, lz, yaw) in &ROAD_LAMP_SITES {
        let fwd = Vec3::new(yaw.cos(), 0.0, yaw.sin());
        let head =
            Vec3::new(MONUMENT_X + lx, ground + 5.8 + 1.35 - 0.06, MONUMENT_Z + lz) + fwd * 1.75;
        anchors.push(LampLightAnchor {
            position: head,
            color: ROAD_LAMP_LIGHT_COLOR,
            radius: ROAD_LAMP_LIGHT_RADIUS_M,
            intensity: ROAD_LAMP_LIGHT_INTENSITY,
        });
    }
    anchors
}

/// GPU-ready lamp lights for the Chongqing plaza, using the deck height the
/// plaza props are built on. Host patch request: extend `lights` in
/// `app/render.rs::draw_frame` with this inside the `geography_cq::active()`
/// branch so lamp pools land on the pavement at sunset.
pub fn plaza_lamp_local_lights() -> Vec<engine_render::LocalLightGpu> {
    let ground = chunk_ground_y(MONUMENT_X, MONUMENT_Z).unwrap_or(PLAZA_DECK_Y);
    lamp_light_anchors(ground)
        .into_iter()
        .map(|anchor| engine_render::LocalLightGpu {
            pos_radius: [
                anchor.position.x,
                anchor.position.y,
                anchor.position.z,
                anchor.radius,
            ],
            color_int: [
                anchor.color.x,
                anchor.color.y,
                anchor.color.z,
                anchor.intensity,
            ],
        })
        .collect()
}

/// Square-section bar from `a` to `b` whose faces look along `out_dir`.
///
/// Six of these chained together read as the photo's curved wrought-iron arm
/// without needing a spline: the segment length is short enough that the joint
/// is hidden at plaza distance.
pub(super) fn prop_bar(out: &mut CpuMesh, a: Vec3, b: Vec3, radius: f32, out_dir: Vec3) {
    let axis = (b - a).normalize_or_zero();
    if axis.length_squared() < 0.5 {
        return;
    }
    let side = axis.cross(out_dir).normalize_or_zero() * radius;
    let up = side.cross(axis).normalize_or_zero() * radius;
    if side.length_squared() < 1e-6 || up.length_squared() < 1e-6 {
        return;
    }
    prop_quad(
        out,
        [a - side - up, b - side - up, b + side - up, a + side - up],
        -up,
    );
    prop_quad(
        out,
        [a - side + up, b - side + up, b + side + up, a + side + up],
        up,
    );
    prop_quad(
        out,
        [a - side - up, b - side - up, b - side + up, a - side + up],
        -side,
    );
    prop_quad(
        out,
        [a + side - up, b + side - up, b + side + up, a + side + up],
        side,
    );
}

/// One chandelier lamp: granite plinth, dark cast-iron post, four curved arms
/// and five bell-shaped shades (four on the arms, one at the crown).
pub(super) fn push_lamp(
    stone: &mut CpuMesh,
    iron: &mut CpuMesh,
    bells: &mut CpuMesh,
    x: f32,
    z: f32,
    base: f32,
) {
    use std::f32::consts::{FRAC_PI_4, TAU};
    // 2-tier circular granite bench-pedestal matching the Jiefangbei reference.
    oct_ring(stone, x, z, 0.94, base, base + 0.36);
    oct_lid(stone, x, z, 0.94, base + 0.36);
    oct_ring(stone, x, z, 0.54, base + 0.36, base + 0.68);
    oct_lid(stone, x, z, 0.54, base + 0.68);
    // Cast-iron pedestal, collar and slim octagonal post.
    oct_frustum(iron, x, z, 0.26, 0.17, base + 0.68, base + 1.18);
    oct_ring(iron, x, z, 0.155, base + 1.02, base + 1.10);
    oct_ring(iron, x, z, 0.095, base + 1.10, base + 3.42);
    oct_ring(iron, x, z, 0.135, base + 3.42, base + 3.52);
    oct_ring(iron, x, z, 0.16, base + 3.52, base + 3.66);
    // Four arms out of the hub, curving up to the ring the bells hang from.
    for arm in 0..4 {
        let ang = TAU * arm as f32 / 4.0 + FRAC_PI_4 * 0.5;
        let (sin, cos) = ang.sin_cos();
        let radial = Vec3::new(cos, 0.0, sin);
        let mut prev = Vec3::new(x, base + 3.58, z) + radial * 0.08;
        for step in 1..=6 {
            let t = step as f32 / 6.0;
            let r = 0.08 + (LAMP_ARM_REACH_M - 0.08) * t;
            let y = base + 3.58 + 0.44 * t * t;
            let next = Vec3::new(x, y, z) + radial * r;
            prop_bar(iron, prev, next, 0.034, radial);
            prev = next;
        }
        // Hanger from the arm tip down to the bell throat.
        let tip = Vec3::new(x, base + 4.02, z) + radial * LAMP_ARM_REACH_M;
        prop_bar(
            iron,
            tip,
            Vec3::new(x, base + 3.92, z) + radial * LAMP_ARM_REACH_M,
            0.026,
            radial,
        );
        // Bell shade: narrow throat under the hanger, flaring to the open mouth.
        // The photo's bells are tall cones (0.54 m over a 0.54 m mouth), not the
        // squat globes they replaced.
        let (bx, bz) = (x + cos * LAMP_ARM_REACH_M, z + sin * LAMP_ARM_REACH_M);
        for (a0, a1, y0, y1) in [
            (0.11f32, 0.14f32, 3.92f32, 3.80f32),
            (0.14, 0.18, 3.80, 3.66),
            (0.18, 0.22, 3.66, 3.52),
            (0.22, 0.25, 3.52, 3.40),
            (0.25, 0.27, 3.40, 3.34),
        ] {
            oct_frustum(bells, bx, bz, a0, a1, base + y0, base + y1);
        }
        // The mouth is a lit lens, so the shade reads hollow without a second
        // inner shell.
        prop_disc(bells, bx, bz, 0.27, base + 3.34, 8, false);
    }
    // Crown bell above the hub, then the finial that tops out at LAMP_HEIGHT_M.
    oct_ring(iron, x, z, 0.085, base + 3.66, base + 3.90);
    for (a0, a1, y0, y1) in [
        (0.30f32, 0.23f32, 3.90f32, 4.08f32),
        (0.23, 0.17, 4.08, 4.20),
        (0.17, 0.12, 4.20, 4.30),
    ] {
        oct_frustum(bells, x, z, a0, a1, base + y0, base + y1);
    }
    prop_disc(bells, x, z, 0.30, base + 3.90, 8, false);
    oct_ring(iron, x, z, 0.030, base + 4.30, base + 4.44);
    oct_frustum(iron, x, z, 0.05, 0.012, base + 4.44, base + LAMP_HEIGHT_M);
}

/// The chandelier lamp ring: one draw per surface family.
///
/// Dark cast iron carries the post, arms and hangers; the bells are lantern
/// glass; the plinth is the plaza granite, so a burst resolves through the same
/// material-keyed demolition policies as the rest of the square.
pub fn street_parts(ground: f32) -> Vec<PropMesh> {
    use std::f32::consts::TAU;
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut iron = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut bells = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    for site in chandelier_lamp_sites(ground) {
        push_lamp(&mut stone, &mut iron, &mut bells, site.x, site.z, site.y);
    }
    // Granite plaza bollards ringing the outer pedestrian promenade.
    for k in 0..16 {
        let a = TAU * k as f32 / 16.0 + TAU / 32.0;
        let bx = MONUMENT_X + a.cos() * (LAMP_RING_R_M + 4.2);
        let bz = MONUMENT_Z + a.sin() * (LAMP_RING_R_M + 4.2);
        oct_frustum(&mut stone, bx, bz, 0.14, 0.13, ground, ground + 0.72);
        oct_frustum(&mut iron, bx, bz, 0.145, 0.10, ground + 0.72, ground + 0.80);
    }
    // Monument perimeter chain-linked bollard ring (r = 10.6 m, 24 posts + iron chains).
    pub(super) const CHAIN_POSTS: usize = 24;
    pub(super) const CHAIN_R: f32 = 10.6;
    for k in 0..CHAIN_POSTS {
        let a0 = TAU * k as f32 / CHAIN_POSTS as f32;
        let a1 = TAU * ((k + 1) % CHAIN_POSTS) as f32 / CHAIN_POSTS as f32;
        let p0 = Vec3::new(
            MONUMENT_X + a0.cos() * CHAIN_R,
            ground,
            MONUMENT_Z + a0.sin() * CHAIN_R,
        );
        let p1 = Vec3::new(
            MONUMENT_X + a1.cos() * CHAIN_R,
            ground,
            MONUMENT_Z + a1.sin() * CHAIN_R,
        );
        oct_frustum(&mut stone, p0.x, p0.z, 0.10, 0.09, ground, ground + 0.58);
        oct_frustum(
            &mut iron,
            p0.x,
            p0.z,
            0.11,
            0.06,
            ground + 0.58,
            ground + 0.66,
        );
        // Leave south-facing entrance gap clear.
        if (a0 - std::f32::consts::FRAC_PI_2).abs() > 0.24 {
            let mid = (p0 + p1) * 0.5;
            let rad = Vec3::new(mid.x - MONUMENT_X, 0.0, mid.z - MONUMENT_Z).normalize_or_zero();
            prop_bar(
                &mut iron,
                p0 + Vec3::Y * 0.52,
                mid + Vec3::Y * 0.41,
                0.022,
                rad,
            );
            prop_bar(
                &mut iron,
                mid + Vec3::Y * 0.41,
                p1 + Vec3::Y * 0.52,
                0.022,
                rad,
            );
        }
    }
    // Dual-compartment hooded municipal trash bins (`果皮箱`) around the promenade.
    for &(ox, oz) in &[
        (-15.0f32, 16.0f32),
        (16.5, 14.5),
        (-18.0, -15.0),
        (19.0, -12.0),
    ] {
        let tx = MONUMENT_X + ox;
        let tz = MONUMENT_Z + oz;
        axis_box(
            &mut stone,
            Vec3::new(tx - 0.54, ground, tz - 0.25),
            Vec3::new(tx + 0.54, ground + 0.10, tz + 0.25),
        );
        axis_box(
            &mut iron,
            Vec3::new(tx - 0.49, ground + 0.10, tz - 0.21),
            Vec3::new(tx - 0.03, ground + 0.88, tz + 0.21),
        );
        axis_box(
            &mut iron,
            Vec3::new(tx + 0.03, ground + 0.10, tz - 0.21),
            Vec3::new(tx + 0.49, ground + 0.88, tz + 0.21),
        );
        axis_box(
            &mut iron,
            Vec3::new(tx - 0.52, ground + 0.96, tz - 0.24),
            Vec3::new(tx + 0.52, ground + 1.06, tz + 0.24),
        );
    }
    // Twin brushed-steel electrical transformer cabinets (`配电箱`) on concrete pads.
    for &(ox, oz) in &[(13.5f32, 22.0f32), (-23.0, 9.0)] {
        let ex = MONUMENT_X + ox;
        let ez = MONUMENT_Z + oz;
        axis_box(
            &mut stone,
            Vec3::new(ex - 0.85, ground, ez - 0.42),
            Vec3::new(ex + 0.85, ground + 0.16, ez + 0.42),
        );
        axis_box(
            &mut iron,
            Vec3::new(ex - 0.78, ground + 0.16, ez - 0.36),
            Vec3::new(ex - 0.02, ground + 1.48, ez + 0.36),
        );
        axis_box(
            &mut iron,
            Vec3::new(ex + 0.02, ground + 0.16, ez - 0.36),
            Vec3::new(ex + 0.78, ground + 1.48, ez + 0.36),
        );
    }
    // Two Chongqing vendor canopy pushcarts (4-post frame, counter chest, spoked wheels).
    for &(cx, cz) in &[(-14.5f32, 11.5f32), (24.0, 8.5)] {
        let vx = MONUMENT_X + cx;
        let vz = MONUMENT_Z + cz;
        axis_box(
            &mut iron,
            Vec3::new(vx - 0.92, ground + 0.28, vz - 0.48),
            Vec3::new(vx + 0.92, ground + 1.02, vz + 0.48),
        );
        axis_box(
            &mut iron,
            Vec3::new(vx - 1.06, ground + 1.00, vz - 0.56),
            Vec3::new(vx + 1.06, ground + 1.08, vz + 0.56),
        );
        for &(px, pz) in &[
            (-0.92f32, -0.46f32),
            (0.92, -0.46),
            (-0.92, 0.46),
            (0.92, 0.46),
        ] {
            axis_box(
                &mut iron,
                Vec3::new(vx + px - 0.03, ground + 1.08, vz + pz - 0.03),
                Vec3::new(vx + px + 0.03, ground + 2.18, vz + pz + 0.03),
            );
        }
        axis_box(
            &mut iron,
            Vec3::new(vx - 1.08, ground + 2.18, vz - 0.58),
            Vec3::new(vx + 1.08, ground + 2.34, vz + 0.58),
        );
        // Side wheels resting on ground.
        for side in [-0.54f32, 0.54] {
            oct_frustum(
                &mut iron,
                vx - 0.55,
                vz + side,
                0.28,
                0.28,
                ground,
                ground + 0.06,
            );
        }
    }
    // Stainless U-bollards flanking the pedestrian plaza entries.
    for &(ux, uz) in &[
        (-6.0f32, 29.0f32),
        (6.0, 29.0),
        (-29.0, -5.0),
        (-29.0, 5.0),
        (29.0, -5.0),
        (29.0, 5.0),
    ] {
        let bx = MONUMENT_X + ux;
        let bz = MONUMENT_Z + uz;
        prop_bar(
            &mut iron,
            Vec3::new(bx - 0.36, ground, bz),
            Vec3::new(bx - 0.36, ground + 0.80, bz),
            0.035,
            Vec3::Z,
        );
        prop_bar(
            &mut iron,
            Vec3::new(bx + 0.36, ground, bz),
            Vec3::new(bx + 0.36, ground + 0.80, bz),
            0.035,
            Vec3::Z,
        );
        prop_bar(
            &mut iron,
            Vec3::new(bx - 0.36, ground + 0.80, bz),
            Vec3::new(bx + 0.36, ground + 0.80, bz),
            0.035,
            Vec3::Z,
        );
    }
    let mut out = Vec::new();
    for (mut mesh, tile, rough, metallic, tint, family) in [
        (
            iron,
            0.8f32,
            0.40f32,
            0.82f32,
            Vec3::new(0.24, 0.25, 0.27),
            "cq_painted_metal",
        ),
        (bells, 0.5, 0.34, 0.15, LAMP_GLASS_TINT, "cq_lamp_enamel"),
        (
            stone,
            1.2,
            0.72,
            0.0,
            Vec3::new(0.46, 0.46, 0.45),
            "cq_plaza_granite",
        ),
    ] {
        repair_winding(&mut mesh);
        reproject_uvs(&mut mesh, tile);
        out.push(PropMesh::textured(
            mesh, family, rough, metallic, tint, false,
        ));
    }
    out
}

/// Companion v0.2.17 Chongqing street accents kept separate from
/// [`street_parts`] so the 3-draw lamp contract stays intact: curved-arm road
/// lamps, bilingual street-name signposts, the red spiral sculpture, vertical
/// crimson banners, and the pastel-pink snack cart canopy.
pub(super) fn street_accents(ground: f32) -> Vec<PropMesh> {
    let mut iron = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut bells = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut sign_blue = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut crimson = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut pink_canopy = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Curved single-arm municipal road streetlamps (`单臂路灯`) along CBD street approaches.
    for &(lx, lz, yaw) in &ROAD_LAMP_SITES {
        let px = MONUMENT_X + lx;
        let pz = MONUMENT_Z + lz;
        let fwd = Vec3::new(yaw.cos(), 0.0, yaw.sin());
        oct_frustum(&mut stone, px, pz, 0.22, 0.19, ground, ground + 0.32);
        oct_frustum(&mut iron, px, pz, 0.12, 0.075, ground + 0.32, ground + 5.8);
        let mut prev = Vec3::new(px, ground + 5.8, pz);
        for s in 1..=5 {
            let t = s as f32 / 5.0;
            let next = Vec3::new(
                px,
                ground + 5.8 + 1.35 * (t * std::f32::consts::FRAC_PI_2).sin(),
                pz,
            ) + fwd * (1.75 * t);
            prop_bar(&mut iron, prev, next, 0.042, Vec3::Y);
            if s <= 3 {
                let rib = next - Vec3::Y * 0.26;
                prop_bar(&mut iron, prev - Vec3::Y * 0.18, rib, 0.020, Vec3::Y);
            }
            prev = next;
        }
        axis_box(
            &mut iron,
            prev + Vec3::new(-0.20, -0.02, -0.14),
            prev + Vec3::new(0.20, 0.10, 0.14),
        );
        axis_box(
            &mut bells,
            prev + Vec3::new(-0.16, -0.07, -0.10),
            prev + Vec3::new(0.16, -0.02, 0.10),
        );
    }
    // Bilingual CQ street-name signposts (`民族路` / `邹容路` / `八一路` / `民权路`).
    for &(sx, sz) in &[(-9.0f32, 26.5f32), (9.0, 26.5), (-26.5, 9.0), (26.5, -9.0)] {
        let bx = MONUMENT_X + sx;
        let bz = MONUMENT_Z + sz;
        oct_frustum(&mut iron, bx, bz, 0.045, 0.04, ground, ground + 2.55);
        axis_box(
            &mut sign_blue,
            Vec3::new(bx - 0.56, ground + 2.18, bz - 0.04),
            Vec3::new(bx + 0.56, ground + 2.48, bz + 0.04),
        );
        axis_box(
            &mut sign_blue,
            Vec3::new(bx - 0.04, ground + 1.88, bz - 0.56),
            Vec3::new(bx + 0.04, ground + 2.18, bz + 0.56),
        );
    }
    // Civic red spiral ring sculpture on circular granite plinth (SE plaza accent).
    let rx = MONUMENT_X + 26.5;
    let rz = MONUMENT_Z + 22.0;
    oct_ring(&mut stone, rx, rz, 2.2, ground, ground + 0.55);
    oct_lid(&mut stone, rx, rz, 2.2, ground + 0.55);
    for seg in 0..16 {
        let t0 = seg as f32 / 16.0 * std::f32::consts::PI * 1.35;
        let t1 = (seg + 1) as f32 / 16.0 * std::f32::consts::PI * 1.35;
        let r = 2.6;
        let p0 = Vec3::new(
            rx + t0.cos() * r,
            ground + 0.55 + t0.sin() * 2.8,
            rz + t0 * 0.25,
        );
        let p1 = Vec3::new(
            rx + t1.cos() * r,
            ground + 0.55 + t1.sin() * 2.8,
            rz + t1 * 0.25,
        );
        prop_bar(&mut crimson, p0, p1, 0.16, Vec3::Z);
        let p0_in = Vec3::new(
            rx + t0.cos() * (r - 0.45),
            ground + 0.55 + t0.sin() * 2.35,
            rz + t0 * 0.25,
        );
        let p1_in = Vec3::new(
            rx + t1.cos() * (r - 0.45),
            ground + 0.55 + t1.sin() * 2.35,
            rz + t1 * 0.25,
        );
        prop_bar(&mut crimson, p0_in, p1_in, 0.10, Vec3::Z);
        prop_bar(&mut crimson, p0, p0_in, 0.06, Vec3::Z);
    }
    // Modest vertical crimson architectural banner on the east plaza edge
    // (west banner removed so it never blocks Chongbai's `重百大楼` sign;
    // scaled down so it frames the street without towering beside GUCCI).
    for &(bx, bz) in &[(38.0f32, 18.0f32)] {
        let wx = MONUMENT_X + bx;
        let wz = MONUMENT_Z + bz;
        axis_box(
            &mut iron,
            Vec3::new(wx - 0.09, ground, wz - 0.09),
            Vec3::new(wx + 0.09, ground + 8.6, wz + 0.09),
        );
        axis_box(
            &mut crimson,
            Vec3::new(wx - 0.48, ground + 3.6, wz - 0.04),
            Vec3::new(wx + 0.48, ground + 7.2, wz + 0.04),
        );
    }
    // Pastel-pink pitched canopy roof accent for the east snack cart.
    let px = MONUMENT_X + 24.0;
    let pz = MONUMENT_Z + 8.5;
    axis_box(
        &mut pink_canopy,
        Vec3::new(px - 1.06, ground + 2.26, pz - 0.58),
        Vec3::new(px + 1.06, ground + 2.48, pz + 0.58),
    );
    let mut out = Vec::new();
    for (mut mesh, tile, rough, metallic, tint, family) in [
        (
            iron,
            0.8f32,
            0.40f32,
            0.82f32,
            Vec3::new(0.24, 0.25, 0.27),
            "cq_painted_metal",
        ),
        (bells, 0.5, 0.34, 0.15, LAMP_GLASS_TINT, "cq_lamp_enamel"),
        (
            sign_blue,
            0.8,
            0.36,
            0.25,
            Vec3::new(0.14, 0.34, 0.68),
            "cq_painted_metal",
        ),
        (
            crimson,
            1.0,
            0.62,
            0.10,
            Vec3::new(0.58, 0.14, 0.13),
            "cq_painted_metal",
        ),
        (
            pink_canopy,
            1.0,
            0.78,
            0.0,
            Vec3::new(0.90, 0.66, 0.66),
            "cq_monument_stone",
        ),
        (
            stone,
            1.2,
            0.72,
            0.0,
            Vec3::new(0.46, 0.46, 0.45),
            "cq_plaza_granite",
        ),
    ] {
        repair_winding(&mut mesh);
        reproject_uvs(&mut mesh, tile);
        out.push(PropMesh::textured(
            mesh, family, rough, metallic, tint, false,
        ));
    }
    out
}

// ---------------------------------------------------------------------------
// 解放碑 plaza build-out: paving, ring, planting, LEDs, trees and lamps
// ---------------------------------------------------------------------------
pub(super) fn plaza_props(ground: f32) -> Vec<PropMesh> {
    use std::f32::consts::TAU;
    let deck = ground;
    let mut perimeter = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ring = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut planter_stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut hedge = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Decorative anodized metal columns (no emissive channel): the blue elements
    // flanking the monument in the old build were light props, the reference has
    // real columns.
    let mut columns = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut led_amber = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut led_red = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // Large stone-slab paving, built in its own function so the plaza proper
    // stays a composition of bands, planting and street furniture.
    let mut paving = paving_parts(deck);

    // Terracotta ring around the monument, outside the planted band. It sits
    // 36 mm proud of the paving slabs so there is zero depth-buffer Z-fighting
    // from overview or aerial angles.
    prop_annulus(
        &mut ring,
        MONUMENT_X,
        MONUMENT_Z,
        17.2,
        23.6,
        deck + PAVING_LIFT_M + 0.036,
        72,
        true,
    );

    // Planted band with four stair openings (E / S / W / N).
    let band_inner = 12.0;
    let band_outer = 15.6;
    let band_top = deck + 0.44;
    let gap = 1.9 / band_inner;
    for k in 0..4 {
        let centre_angle = k as f32 * TAU / 4.0;
        let a0 = centre_angle + gap;
        let a1 = centre_angle + TAU / 4.0 - gap;
        // Top face of the hedge arc.
        let segments = 10;
        for s in 0..segments {
            let b0 = a0 + (a1 - a0) * s as f32 / segments as f32;
            let b1 = a0 + (a1 - a0) * (s + 1) as f32 / segments as f32;
            let at = |a: f32, r: f32| {
                Vec3::new(MONUMENT_X + a.cos() * r, band_top, MONUMENT_Z + a.sin() * r)
            };
            prop_quad(
                &mut hedge,
                [
                    at(b0, band_inner),
                    at(b0, band_outer),
                    at(b1, band_outer),
                    at(b1, band_inner),
                ],
                Vec3::Y,
            );
        }
        // Planter walls: outer face and inner face.
        prop_wall_arc(
            &mut planter_stone,
            MONUMENT_X,
            MONUMENT_Z,
            band_outer,
            a0,
            a1,
            deck + 0.06,
            band_top,
            10,
            false,
        );
        prop_wall_arc(
            &mut planter_stone,
            MONUMENT_X,
            MONUMENT_Z,
            band_inner,
            a0,
            a1,
            deck + 0.06,
            band_top,
            10,
            true,
        );
        // Three granite treads across the opening.
        for step in 0..3 {
            let r0 = band_inner + (band_outer - band_inner) * step as f32 / 3.0;
            let r1 = band_inner + (band_outer - band_inner) * (step + 1) as f32 / 3.0;
            let y = deck + 0.44 * (step + 1) as f32 / 3.0;
            let a_start = centre_angle - gap;
            let a_end = centre_angle + gap;
            let at =
                |a: f32, r: f32| Vec3::new(MONUMENT_X + a.cos() * r, y, MONUMENT_Z + a.sin() * r);
            prop_quad(
                &mut planter_stone,
                [
                    at(a_start, r0),
                    at(a_start, r1),
                    at(a_end, r1),
                    at(a_end, r0),
                ],
                Vec3::Y,
            );
        }
    }

    // Trees, shrubs and planters live in `foliage_cq` (v0.2.8 foliage pass).
    // Street furniture and paving are built by their own functions: the
    // chandelier lamps replaced the old five-globe clusters, and the slab
    // paving replaced the flat diagonal band grid.
    let mut street = street_parts(deck);
    let mut accents = street_accents(deck);

    // Decorative metal columns along the podium frontages that frame the square.
    // The old build put cyan LED media walls here; in the reference these are
    // anodized blue-grey columns, so the colonnades stand where the light props
    // were and no `cq_led_*` family is assigned to them.
    // 重庆时代广场 south face: four columns under the podium band.
    push_colonnade(
        &mut columns,
        Vec2::new(321.7, 642.9),
        Vec2::new(-0.551, 0.835),
        4,
        6.4,
    );
    // 金鹰财富中心 north-east corner: five columns wrapping the corner wall.
    push_colonnade(
        &mut columns,
        Vec2::new(434.7, 652.9),
        Vec2::new(-0.527, 0.850),
        5,
        6.4,
    );
    // 大都会东方广场 podium, south-east across 邹容路.
    push_billboard(
        &mut led_amber,
        Vec3::new(500.0, deck + 14.0, 726.6),
        Vec3::new(-0.460, 0.0, 0.888),
        24.0,
        12.0,
    );
    // 新华国际 north face, closing the south end of the square.
    push_billboard(
        &mut led_red,
        Vec3::new(309.4, deck + 12.0, 820.0),
        Vec3::new(0.484, 0.0, -0.876),
        18.0,
        10.0,
    );
    // Note: removed the old 92 m x 8.4 m `led_amber` billboard at
    // x=281.2, z=664.0 — it spanned Zourong Rd between Times Square and
    // Chongbai and appeared as a ghost panel after damage swaps.

    for part in [
        &mut perimeter,
        &mut ring,
        &mut planter_stone,
        &mut hedge,
        &mut columns,
        &mut led_amber,
        &mut led_red,
    ] {
        repair_winding(part);
    }
    reproject_uvs(&mut perimeter, 3.2);
    reproject_uvs(&mut ring, 6.0);
    reproject_uvs(&mut planter_stone, 2.0);
    reproject_uvs(&mut hedge, 1.5);
    reproject_uvs(&mut columns, 1.4);
    reproject_uvs(&mut led_amber, 8.0);
    reproject_uvs(&mut led_red, 8.0);

    let mut props = Vec::new();
    props.append(&mut paving);
    props.append(&mut street);
    props.append(&mut accents);
    props.extend([
        PropMesh::textured(
            perimeter,
            "cq_plaza_granite",
            0.66,
            0.0,
            Vec3::new(0.46, 0.46, 0.45),
            false,
        )
        .no_shadow(),
        // v0.2.20 (W4): replace the editor-bright terracotta annulus with dark
        // flamed basalt-granite and deepen the planted band to olive Podocarpus.
        PropMesh::textured(
            ring,
            "cq_monument_granite",
            0.80,
            0.0,
            Vec3::new(0.72, 0.73, 0.75),
            false,
        )
        .no_shadow(),
        PropMesh::textured(
            planter_stone,
            "cq_plaza_granite",
            0.72,
            0.0,
            Vec3::new(0.48, 0.48, 0.47),
            false,
        ),
        PropMesh::textured(
            hedge,
            "cq_plaza_hedge",
            0.90,
            0.0,
            Vec3::new(0.28, 0.38, 0.25),
            false,
        )
        .no_shadow(),
        // Decorative anodized metal columns: metallic, mid roughness, and a tint
        // at 1.0 so `pbr.wgsl` never adds an emissive term.
        PropMesh::textured(columns, "cq_metal_column", 0.38, 0.85, Vec3::ONE, false),
        PropMesh::textured(led_amber, "cq_led_amber", 0.24, 0.0, LED_AMBER_TINT, false),
        PropMesh::textured(led_red, "cq_led_red", 0.24, 0.0, LED_RED_TINT, false),
    ]);
    // The v0.2.8 foliage pass: three tree species, shrubs and planters.
    props.extend(crate::city_chunks::foliage_cq::plaza_foliage(deck));
    props
}

/// Decorative anodized metal column of the plaza colonnades: height and radius
/// in metres. Tall enough to frame the monument from the square edge, slim
/// enough to stay a column instead of a light pylon.
pub const COLUMN_HEIGHT_M: f32 = 10.6;
/// Shaft radius of a plaza column.
pub const COLUMN_RADIUS_M: f32 = 0.55;

/// One decorative metal column: plinth, fluted shaft and capital.
///
/// The whole column is a single anodized-metal material with no emissive tint,
/// which is what separates it from the light props it replaced.
pub(super) fn push_column(out: &mut CpuMesh, base: Vec3, height: f32, radius: f32) {
    use std::f32::consts::TAU;
    let plinth = radius * 1.55;
    axis_box(
        out,
        Vec3::new(base.x - plinth, base.y - 0.05, base.z - plinth),
        Vec3::new(base.x + plinth, base.y + 0.62, base.z + plinth),
    );
    // Fluted shaft (12 sides). `prop_wall_arc` supplies outward normals;
    // `repair_winding` normalises the triangle order afterwards.
    prop_wall_arc(
        out,
        base.x,
        base.z,
        radius,
        0.0,
        TAU,
        base.y + 0.62,
        base.y + height - 0.55,
        12,
        false,
    );
    // Capital: a wider drum under a plate.
    prop_wall_arc(
        out,
        base.x,
        base.z,
        radius * 1.22,
        0.0,
        TAU,
        base.y + height - 0.55,
        base.y + height - 0.20,
        12,
        false,
    );
    prop_disc(
        out,
        base.x,
        base.z,
        radius * 1.34,
        base.y + height - 0.20,
        12,
        true,
    );
}

/// A row of `count` columns centred on `centre`, laid out along `normal`'s
/// tangent and standing `offset` metres out from the podium face.
pub(super) fn push_colonnade(
    out: &mut CpuMesh,
    centre: Vec2,
    normal: Vec2,
    count: usize,
    spacing: f32,
) {
    let n = normal.normalize_or_zero();
    let tangent = Vec2::new(n.y, -n.x);
    for k in 0..count {
        let offset = (k as f32 - (count as f32 - 1.0) * 0.5) * spacing;
        let p = centre + tangent * offset + n * 1.35;
        let base = terrain_y(p.x, p.y);
        push_column(
            out,
            Vec3::new(p.x, base, p.y),
            COLUMN_HEIGHT_M,
            COLUMN_RADIUS_M,
        );
    }
}

/// LED billboard mounted on a podium wall, facing `normal`.
pub(super) fn push_billboard(out: &mut CpuMesh, base: Vec3, normal: Vec3, width: f32, height: f32) {
    let n = Vec3::new(normal.x, 0.0, normal.z).normalize_or_zero();
    let right = Vec3::new(n.z, 0.0, -n.x);
    let centre = base + n * 0.42;
    let hw = width * 0.5;
    let at = |s: f32, y: f32| centre + right * (s * hw) + Vec3::Y * (y - base.y);
    prop_quad(
        out,
        [
            at(-1.0, base.y),
            at(1.0, base.y),
            at(1.0, base.y + height),
            at(-1.0, base.y + height),
        ],
        n,
    );
}

/// Triangular LED wall (金鹰财富中心), apex up, on a podium face.
pub(super) fn push_triangle_wall(
    out: &mut CpuMesh,
    base: Vec3,
    normal: Vec3,
    width: f32,
    height: f32,
) {
    let n = Vec3::new(normal.x, 0.0, normal.z).normalize_or_zero();
    let right = Vec3::new(n.z, 0.0, -n.x);
    let centre = base + n * 0.55;
    let hw = width * 0.5;
    prop_tri(
        out,
        [
            centre - right * hw,
            centre + right * hw,
            centre + Vec3::Y * height,
        ],
        n,
    );
}

// ---------------------------------------------------------------------------
// Landmark facade dressing: shadow bands, stone fins, crowns and LED walls
// ---------------------------------------------------------------------------

/// Per-tower facade parameters, keyed by the OSM way id the skyline uses.
///
/// `band_m` is the projecting floor-band spacing (four floors for the glass
/// towers, three for 新华, one for 时代广场's precast grid), `fin_m` is the
/// vertical stone-fin spacing (0 = none), `podium_m` the granite/tile base.
pub(super) struct FacadeDressing {
    pub(super) osm_id: u64,
    pub(super) band_m: f32,
    pub(super) fin_m: f32,
    pub(super) fin_depth: f32,
    pub(super) podium_m: f32,
    pub(super) crown: bool,
}

pub(super) const FACADE_DRESSING: &[FacadeDressing] = &[
    // 重庆环球金融中心: 1.5 m curtain module, four-floor shadow bands,
    // triangulated crown. The 1.5 m module is carried by fins at 3 m (the
    // texture supplies the half-module mullion).
    FacadeDressing {
        osm_id: 1314075403,
        band_m: 12.8,
        fin_m: 3.0,
        fin_depth: 0.30,
        podium_m: 24.0,
        crown: true,
    },
    // 英利: silver-blue glass with deep stone fins.
    FacadeDressing {
        osm_id: 704026256,
        band_m: 12.8,
        fin_m: 3.2,
        fin_depth: 0.55,
        podium_m: 20.0,
        crown: false,
    },
    // 世界贸易中心: granite podium, blue-grey glass shaft.
    FacadeDressing {
        osm_id: 64902246,
        band_m: 12.8,
        fin_m: 0.0,
        fin_depth: 0.0,
        podium_m: 18.0,
        crown: false,
    },
    FacadeDressing {
        osm_id: 412612151,
        band_m: 12.8,
        fin_m: 4.2,
        fin_depth: 0.28,
        podium_m: 12.0,
        crown: false,
    },
    // 新华国际: stone piers, three-floor rhythm, dark glass.
    FacadeDressing {
        osm_id: 486221602,
        band_m: 9.6,
        fin_m: 4.6,
        fin_depth: 0.55,
        podium_m: 10.0,
        crown: false,
    },
    FacadeDressing {
        osm_id: 439938678,
        band_m: 12.8,
        fin_m: 3.4,
        fin_depth: 0.35,
        podium_m: 10.0,
        crown: false,
    },
    FacadeDressing {
        osm_id: 1309512033,
        band_m: 12.8,
        fin_m: 3.0,
        fin_depth: 0.30,
        podium_m: 14.0,
        crown: false,
    },
    // 时代广场: precast panels with punched windows (floor grid, no fins).
    FacadeDressing {
        osm_id: 412612144,
        band_m: 3.6,
        fin_m: 0.0,
        fin_depth: 0.0,
        podium_m: 14.0,
        crown: false,
    },
    // 大都会: granite and maroon tile, dark shopfronts.
    FacadeDressing {
        osm_id: 412612147,
        band_m: 6.0,
        fin_m: 0.0,
        fin_depth: 0.0,
        podium_m: 18.0,
        crown: false,
    },
    FacadeDressing {
        osm_id: 230583760,
        band_m: 12.8,
        fin_m: 3.0,
        fin_depth: 0.30,
        podium_m: 10.0,
        crown: false,
    },
];

pub(super) fn lot_by_osm(osm_id: u64) -> Option<&'static LotRow> {
    lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .find(|row| row.osm_id == Some(osm_id))
}

/// Four vertical faces of a parcel: `(mid-point at ground, outward normal,
/// half width)`.
pub(super) fn tower_faces(row: &LotRow, ground: f32) -> [(Vec3, Vec3, f32); 4] {
    let (s, c) = row.yaw_rad.sin_cos();
    let lx = Vec3::new(c, 0.0, s);
    let lz = Vec3::new(-s, 0.0, c);
    let half_x = row.size[0] * 0.5;
    let half_z = row.size[1] * 0.5;
    let base = Vec3::new(row.center[0], ground, row.center[1]);
    [
        (base + lx * half_x, lx, half_z),
        (base - lx * half_x, -lx, half_z),
        (base + lz * half_z, lz, half_x),
        (base - lz * half_z, -lz, half_x),
    ]
}

pub(super) fn face_quad(
    out: &mut CpuMesh,
    base: Vec3,
    normal: Vec3,
    half_w: f32,
    y0: f32,
    y1: f32,
) {
    let t = Vec3::new(normal.z, 0.0, -normal.x);
    let a = base - t * half_w + normal * 0.06;
    let b = base + t * half_w + normal * 0.06;
    prop_quad(
        out,
        [
            Vec3::new(a.x, y0, a.z),
            Vec3::new(b.x, y0, b.z),
            Vec3::new(b.x, y1, b.z),
            Vec3::new(a.x, y1, a.z),
        ],
        normal,
    );
}

/// A vertical stone fin standing `depth` off the facade.
pub(super) fn prop_fin(out: &mut CpuMesh, base: Vec3, normal: Vec3, y0: f32, y1: f32, depth: f32) {
    let t = Vec3::new(normal.z, 0.0, -normal.x);
    let half = 0.09;
    let a = base;
    let b = base + normal * depth;
    let (a0, a1, b0, b1) = (
        Vec3::new(a.x - t.x * half, y0, a.z - t.z * half),
        Vec3::new(a.x + t.x * half, y0, a.z + t.z * half),
        Vec3::new(b.x - t.x * half, y0, b.z - t.z * half),
        Vec3::new(b.x + t.x * half, y0, b.z + t.z * half),
    );
    let up = Vec3::Y * (y1 - y0);
    // Two back-to-back blades so the fin reads from either side.
    prop_quad(out, [a0, b0, b0 + up, a0 + up], t);
    prop_quad(out, [b1, a1, a1 + up, b1 + up], -t);
    prop_quad(out, [b0, b1, b1 + up, b0 + up], normal);
}

/// Flat diagonal ribbon between two points, facing `normal`.
pub(super) fn prop_beam(out: &mut CpuMesh, a: Vec3, b: Vec3, width: f32, normal: Vec3) {
    let t = (b - a).cross(normal).normalize_or_zero() * (width * 0.5);
    prop_quad(out, [a - t, b - t, b + t, a + t], normal);
}

pub(super) fn facade_dressing() -> Vec<PropMesh> {
    let mut bands = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut fins = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut crown = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut podium = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut maroon = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut shopfront = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut columns = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    for spec in FACADE_DRESSING {
        let Some(row) = lot_by_osm(spec.osm_id) else {
            continue;
        };
        let ground = chunk_ground_y(row.center[0], row.center[1]).unwrap_or(0.0);
        let tier_one = lot_height(row) * 0.55;
        let faces = tower_faces(row, ground);
        for (base, normal, half_w) in faces {
            let mut y = ground + 7.0;
            while y < ground + tier_one {
                face_quad(&mut bands, base, normal, half_w, y, y + 0.42);
                y += spec.band_m;
            }
            if spec.fin_m > 0.0 {
                let t = Vec3::new(normal.z, 0.0, -normal.x);
                let count = (half_w * 2.0 / spec.fin_m) as i32;
                for k in -count / 2..=count / 2 {
                    let p = base + t * (k as f32 * spec.fin_m);
                    prop_fin(
                        &mut fins,
                        p,
                        normal,
                        ground,
                        ground + tier_one,
                        spec.fin_depth,
                    );
                }
            }
        }
        if spec.podium_m > 0.0 {
            for (base, normal, half_w) in tower_faces(row, ground) {
                face_quad(
                    &mut podium,
                    base,
                    normal,
                    half_w,
                    ground,
                    ground + spec.podium_m,
                );
            }
        }
        if spec.osm_id == 412612147 {
            // 大都会: maroon tile band over a dark shopfront.
            for (base, normal, half_w) in tower_faces(row, ground) {
                face_quad(
                    &mut maroon,
                    base,
                    normal,
                    half_w,
                    ground + 5.0,
                    ground + 18.0,
                );
                face_quad(&mut shopfront, base, normal, half_w, ground, ground + 4.6);
            }
        }
        if spec.crown {
            // WFC crown: the tier-three roof ring plus four triangular frames
            // rising 18 m to a ridge above the roof.
            let roof = ground + lot_height(row);
            let apex = Vec3::new(row.center[0], roof + 18.0, row.center[1]);
            let (s, c) = row.yaw_rad.sin_cos();
            let lx = Vec3::new(c, 0.0, s) * (row.size[0] * 0.29);
            let lz = Vec3::new(-s, 0.0, c) * (row.size[1] * 0.29);
            let base_c = Vec3::new(row.center[0], roof, row.center[1]);
            let at = |p: Vec3, y: f32| Vec3::new(p.x, y, p.z);
            for (a, b, n) in [
                (base_c + lx + lz, base_c - lx + lz, lz),
                (base_c - lx + lz, base_c - lx - lz, -lx),
                (base_c - lx - lz, base_c + lx - lz, -lz),
                (base_c + lx - lz, base_c + lx + lz, lx),
            ] {
                prop_quad(
                    &mut crown,
                    [
                        at(a, roof),
                        at(b, roof),
                        at(b, roof + 1.4),
                        at(a, roof + 1.4),
                    ],
                    n,
                );
                prop_beam(&mut crown, a, apex, 0.55, n);
                prop_beam(&mut crown, b, apex, 0.55, n);
            }
        }
    }

    // Note: old 92 m x 16 m `mall_glass` billboard at x=281.4, z=664.0 removed
    // because it spanned across Zourong Rd between Times Square and Chongbai.

    // 重庆百货大楼 is not in the OSM slice, so its frontage is authored on the
    // block north-east of the square. It used to be a full-height cyan LED wall;
    // it is now a colonnade of the same anodized columns as the plaza rows.
    push_colonnade(
        &mut columns,
        Vec2::new(406.0, 616.0),
        Vec2::new(0.34, 0.94),
        3,
        5.6,
    );
    for part in [
        &mut bands,
        &mut fins,
        &mut crown,
        &mut podium,
        &mut maroon,
        &mut shopfront,
        &mut columns,
    ] {
        repair_winding(part);
    }
    reproject_uvs(&mut bands, 1.0);
    reproject_uvs(&mut fins, 1.2);
    reproject_uvs(&mut crown, 2.0);
    reproject_uvs(&mut podium, 3.2);
    reproject_uvs(&mut maroon, 2.0);
    reproject_uvs(&mut shopfront, 8.0);
    reproject_uvs(&mut columns, 1.4);

    vec![
        PropMesh::textured(
            bands,
            "cq_painted_metal",
            0.42,
            0.55,
            Vec3::splat(0.42),
            false,
        ),
        PropMesh::textured(
            fins,
            "cq_monument_granite",
            0.52,
            0.0,
            Vec3::new(0.98, 1.00, 1.04),
            false,
        ),
        PropMesh::textured(
            crown,
            "cq_apple_metal",
            0.24,
            0.92,
            Vec3::splat(1.05),
            false,
        ),
        PropMesh::textured(
            podium,
            "cq_plaza_granite",
            0.74,
            0.0,
            Vec3::new(0.62, 0.60, 0.58),
            false,
        ),
        PropMesh::textured(
            maroon,
            "cq_red_band",
            0.52,
            0.06,
            Vec3::new(0.62, 0.34, 0.32),
            false,
        ),
        PropMesh::textured(
            shopfront,
            "cq_apple_glass",
            0.18,
            0.10,
            Vec3::new(0.42, 0.43, 0.46),
            false,
        )
        .no_shadow(),
        // Anodized metal columns: no emissive tint, so the frontage reads as
        // metal columns at night instead of a lit media wall.
        PropMesh::textured(columns, "cq_metal_column", 0.38, 0.85, Vec3::ONE, false),
    ]
}

#[cfg(test)]
mod lamp_light_tests {
    use super::*;

    fn rec709(v: Vec3) -> f32 {
        v.dot(Vec3::new(0.2126, 0.7152, 0.0722))
    }

    #[test]
    fn lamp_glass_tint_is_warm_calibrated_glass() {
        // Keeps the practical-bulb daylight dimming path in pbr.wgsl alive.
        assert!(LAMP_GLASS_TINT.min_element() > 1.4);
        assert!(
            LAMP_GLASS_TINT.x > LAMP_GLASS_TINT.y && LAMP_GLASS_TINT.y > LAMP_GLASS_TINT.z,
            "lamp glass must stay warm, got {:?}",
            LAMP_GLASS_TINT
        );
        let gain = (LAMP_GLASS_TINT - Vec3::splat(1.4)).max(Vec3::ZERO);
        assert!(
            rec709(gain) < 0.92,
            "lamp emissive luma {:.2} crosses the bloom threshold",
            rec709(gain)
        );
        assert!(gain.max_element() < 1.8, "lamp emissive reaches the knee");
    }

    #[test]
    fn led_tints_stay_under_the_soft_knee() {
        for (name, tint) in [("amber", LED_AMBER_TINT), ("red", LED_RED_TINT)] {
            // Existing plaza test contract: media walls stay lit.
            assert!(tint.max_element() > 2.0, "{name} wall stopped emitting");
            assert!(
                tint.max_element() <= 2.2,
                "{name} wall tint {:?} drifted back toward a white board",
                tint
            );
            let gain = (tint - Vec3::splat(1.4)).max(Vec3::ZERO);
            assert!(gain.max_element() < 1.8, "{name} gain reaches the knee");
        }
        assert!(LED_RED_TINT.x > LED_RED_TINT.y && LED_RED_TINT.y > LED_RED_TINT.z);
    }

    #[test]
    fn lamp_light_anchors_cover_every_built_lamp() {
        let ground = PLAZA_DECK_Y + 0.6;
        let sites = chandelier_lamp_sites(ground);
        let anchors = lamp_light_anchors(ground);
        assert_eq!(anchors.len(), sites.len() + ROAD_LAMP_SITES.len());
        assert!(!sites.is_empty());
        for anchor in &anchors {
            assert!(
                anchor.color.x > anchor.color.y && anchor.color.y > anchor.color.z,
                "anchor colour {:?} is not warm",
                anchor.color
            );
            assert!((8.0..=22.0).contains(&anchor.radius));
            assert!((2.0..=8.0).contains(&anchor.intensity));
        }
        // Chandelier pools sit at crown-bell height above each post.
        for (site, anchor) in sites.iter().zip(anchors.iter()) {
            assert!((anchor.position.x - site.x).abs() < 1e-3);
            assert!((anchor.position.z - site.z).abs() < 1e-3);
            assert!((anchor.position.y - (site.y + 3.72)).abs() < 1e-3);
        }
    }
}
