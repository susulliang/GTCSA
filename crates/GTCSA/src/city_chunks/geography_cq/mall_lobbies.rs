//! Enterable mall ground-floor lobbies & steep alley stairs.

use super::*;

/// Push a single quad with explicit UV corners `[a, b, c, d]` (auto-wound to face `normal`).
pub(super) fn push_uv_quad(
    out: &mut CpuMesh,
    corners: [(Vec3, [f32; 2]); 4],
    normal: Vec3,
    tangent: Vec3,
) {
    let base = out.verts.len() as u32;
    let n_vec = normal.normalize_or_zero();
    let n = n_vec.to_array();
    let t = [tangent.x, tangent.y, tangent.z, 1.0];
    let geo = (corners[1].0 - corners[0].0).cross(corners[2].0 - corners[0].0);
    let flip = geo.dot(n_vec) < 0.0;
    for (pos, uv) in corners {
        out.verts.push(Vertex {
            pos: pos.to_array(),
            normal: n,
            uv,
            tangent: t,
        });
    }
    if flip {
        out.indices
            .extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    } else {
        out.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Square-section bar from `a` to `b` with UV-mapped faces, used for sloped
/// escalator trusses, handrails and skirt rails. `out_dir` is the horizontal
/// reference axis the square section faces (usually the building `right`).
pub(super) fn push_sloped_bar(out: &mut CpuMesh, a: Vec3, b: Vec3, half_w: f32, out_dir: Vec3) {
    let axis = (b - a).normalize_or_zero();
    if axis.length_squared() < 0.5 {
        return;
    }
    let side = axis.cross(out_dir).normalize_or_zero() * half_w;
    let up = side.cross(axis).normalize_or_zero() * half_w;
    if side.length_squared() < 1e-6 || up.length_squared() < 1e-6 {
        return;
    }
    let len = (b - a).length();
    let w = half_w * 2.0;
    let side_n = side.normalize_or_zero();
    let up_n = up.normalize_or_zero();
    let fwd_n = axis;
    push_uv_quad(
        out,
        [
            (a - side + up, [0.0, 0.0]),
            (b - side + up, [len, 0.0]),
            (b + side + up, [len, w]),
            (a + side + up, [0.0, w]),
        ],
        up_n,
        fwd_n,
    );
    push_uv_quad(
        out,
        [
            (a - side - up, [0.0, 0.0]),
            (a + side - up, [0.0, w]),
            (b + side - up, [len, w]),
            (b - side - up, [len, 0.0]),
        ],
        -up_n,
        fwd_n,
    );
    push_uv_quad(
        out,
        [
            (a - side - up, [0.0, 0.0]),
            (b - side - up, [len, 0.0]),
            (b - side + up, [len, w]),
            (a - side + up, [0.0, w]),
        ],
        -side_n,
        fwd_n,
    );
    push_uv_quad(
        out,
        [
            (a + side - up, [0.0, 0.0]),
            (a + side + up, [0.0, w]),
            (b + side + up, [len, w]),
            (b + side - up, [len, 0.0]),
        ],
        side_n,
        fwd_n,
    );
}

/// Builds a solid oriented 3D box inside a building's `(right, fwd, y)` frame.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_local_box(
    out: &mut CpuMesh,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    r0: f32,
    r1: f32,
    f0: f32,
    f1: f32,
    y0: f32,
    y1: f32,
    uv_scale: f32,
) {
    let pt = |r: f32, f: f32, y: f32| {
        Vec3::new(
            center.x + right.x * r + fwd.x * f,
            y,
            center.y + right.y * r + fwd.y * f,
        )
    };
    let n_fwd = Vec3::new(fwd.x, 0.0, fwd.y);
    let n_back = -n_fwd;
    let n_right = Vec3::new(right.x, 0.0, right.y);
    let n_left = -n_right;
    let w = (r1 - r0).abs().max(0.1) / uv_scale;
    let d = (f1 - f0).abs().max(0.1) / uv_scale;
    let h = (y1 - y0).abs().max(0.1) / uv_scale;

    // Front (+fwd)
    push_uv_quad(
        out,
        [
            (pt(r0, f1, y0), [0.0, h]),
            (pt(r1, f1, y0), [w, h]),
            (pt(r1, f1, y1), [w, 0.0]),
            (pt(r0, f1, y1), [0.0, 0.0]),
        ],
        n_fwd,
        n_right,
    );
    // Back (-fwd)
    push_uv_quad(
        out,
        [
            (pt(r1, f0, y0), [0.0, h]),
            (pt(r0, f0, y0), [w, h]),
            (pt(r0, f0, y1), [w, 0.0]),
            (pt(r1, f0, y1), [0.0, 0.0]),
        ],
        n_back,
        n_left,
    );
    // Left (-right)
    push_uv_quad(
        out,
        [
            (pt(r0, f0, y0), [0.0, h]),
            (pt(r0, f1, y0), [d, h]),
            (pt(r0, f1, y1), [d, 0.0]),
            (pt(r0, f0, y1), [0.0, 0.0]),
        ],
        n_left,
        n_fwd,
    );
    // Right (+right)
    push_uv_quad(
        out,
        [
            (pt(r1, f1, y0), [0.0, h]),
            (pt(r1, f0, y0), [d, h]),
            (pt(r1, f0, y1), [d, 0.0]),
            (pt(r1, f1, y1), [0.0, 0.0]),
        ],
        n_right,
        n_back,
    );
    // Top (+Y)
    push_uv_quad(
        out,
        [
            (pt(r0, f1, y1), [0.0, 0.0]),
            (pt(r1, f1, y1), [w, 0.0]),
            (pt(r1, f0, y1), [w, d]),
            (pt(r0, f0, y1), [0.0, d]),
        ],
        Vec3::Y,
        n_right,
    );
    // Bottom (-Y)
    push_uv_quad(
        out,
        [
            (pt(r0, f0, y0), [0.0, 0.0]),
            (pt(r1, f0, y0), [w, 0.0]),
            (pt(r1, f1, y0), [w, d]),
            (pt(r0, f1, y0), [0.0, d]),
        ],
        Vec3::NEG_Y,
        n_right,
    );
}

/// Samples the highest ground height along a facade's front edge so the
/// first-level storefront never sinks into sloped terrain or plaza paving.
pub(super) fn sample_front_ground(
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    width: f32,
    hd: f32,
    deck: f32,
) -> f32 {
    let mut y = deck;
    for frac in [-0.45f32, 0.0, 0.45] {
        let p = center + right * (width * frac) + fwd * hd;
        if let Some(gy) = chunk_ground_y(p.x, p.y) {
            y = y.max(gy);
        }
    }
    y + 0.04
}

/// Walk-in entrance notch carved through a hero podium's front wall.
///
/// The podium shell and the hero facade quad are re-tiled around the clear
/// opening so the notch is a real gap in both the visible skin and the batch
/// collider: a player walks straight through into the mall lobby behind it.
#[derive(Clone, Copy)]
pub(crate) struct HeroEntrance {
    /// Local right-axis extent of the clear opening.
    pub r0: f32,
    pub r1: f32,
    /// Clear height above the podium floor.
    pub clear_h: f32,
}

/// Builds a UV-mapped hero front facade quad (exact `0..1` UV, zero clipping on
/// level 1), a solid side/back/roof shell, and a deep foundation plinth skirt.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_hero_cbd_base(
    out: &mut Vec<PropMesh>,
    center: Vec2,
    facing: Vec2,
    width: f32,
    depth: f32,
    height: f32,
    deck: f32,
    hero_texture: &'static str,
    side_texture: &'static str,
    side_tint: Vec3,
    entrance: Option<HeroEntrance>,
    facade_lift_m: f32,
) -> (Vec2, Vec2, f32, f32, f32) {
    let fwd = facing.normalize_or_zero();
    // Right-hand basis when facing `fwd` (looking from monument toward the facade,
    // left-to-right across the facade is `right = (+fwd.y, -fwd.x)`).
    let right = Vec2::new(fwd.y, -fwd.x);
    let hw = width * 0.5;
    let hd = depth * 0.5;
    let y0 = sample_front_ground(center, right, fwd, width, hd, deck);
    let y_art0 = y0 + facade_lift_m;
    let y1 = y_art0 + height;

    let pt = |r: f32, f: f32, y: f32| {
        Vec3::new(
            center.x + right.x * r + fwd.x * f,
            y,
            center.y + right.y * r + fwd.y * f,
        )
    };
    let n_fwd = Vec3::new(fwd.x, 0.0, fwd.y);
    let n_right = Vec3::new(right.x, 0.0, right.y);

    // 1. Solid main podium body — re-tiled around the walk-in entrance notch
    //    so the opening pierces both the front face and the back face.
    let mut shell = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    match entrance {
        None => {
            push_local_box(
                &mut shell, center, right, fwd, -hw, hw, -hd, hd, y0, y1, 6.0,
            );
        }
        Some(entrance) => {
            // Hollow out the entire ground-floor mall atrium behind the front
            // wall (y0..y0 + 5.8) so entering any mall opens into a full wide
            // promenade instead of a narrow tunnel!
            let hall_h = 5.8f32.max(entrance.clear_h + 0.6);
            let wall_t = 0.45f32;
            let f_inner = hd - wall_t;
            // Side & rear structural walls (full height).
            push_local_box(
                &mut shell,
                center,
                right,
                fwd,
                -hw,
                -hw + 1.2,
                -hd,
                f_inner,
                y0,
                y1,
                6.0,
            );
            push_local_box(
                &mut shell,
                center,
                right,
                fwd,
                hw - 1.2,
                hw,
                -hd,
                f_inner,
                y0,
                y1,
                6.0,
            );
            push_local_box(
                &mut shell,
                center,
                right,
                fwd,
                -hw + 1.2,
                hw - 1.2,
                -hd,
                -hd + 1.6,
                y0,
                y1,
                6.0,
            );
            // Upper podium storeys above the hollow atrium ceiling.
            push_local_box(
                &mut shell,
                center,
                right,
                fwd,
                -hw + 1.2,
                hw - 1.2,
                -hd + 1.6,
                f_inner,
                y0 + hall_h,
                y1,
                6.0,
            );
            // Front wall flanking the walk-in entrance notch.
            push_local_box(
                &mut shell,
                center,
                right,
                fwd,
                -hw,
                entrance.r0,
                f_inner,
                hd,
                y0,
                y1,
                6.0,
            );
            push_local_box(
                &mut shell,
                center,
                right,
                fwd,
                entrance.r1,
                hw,
                f_inner,
                hd,
                y0,
                y1,
                6.0,
            );
            // Front header above the doorway.
            push_local_box(
                &mut shell,
                center,
                right,
                fwd,
                entrance.r0,
                entrance.r1,
                f_inner,
                hd,
                y0 + entrance.clear_h,
                y1,
                6.0,
            );
        }
    }
    out.push(PropMesh::textured(
        shell,
        side_texture,
        0.68,
        0.05,
        side_tint,
        false,
    ));

    // 2. Solid foundation plinth skirt down to y0 - 3.0 m (anchors on slopes
    //    without burying the first-level storefront doors!)
    let mut plinth = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    push_local_box(
        &mut plinth,
        center,
        right,
        fwd,
        -hw - 0.12,
        hw + 0.12,
        -hd - 0.12,
        hd + 0.18,
        y0 - 3.0,
        y0,
        2.5,
    );
    out.push(PropMesh::textured(
        plinth,
        "cq_plaza_granite",
        0.72,
        0.0,
        Vec3::new(0.42, 0.42, 0.41),
        false,
    ));

    // 3. Hero front facade (exact 0..1 UV mapping, rough 0.42 so POM never
    //    ghosts signage/text at oblique angles!). With an entrance the artwork
    //    is re-tiled into pier/header sub-rects of the same 0..1 sheet, so the
    //    facade art stays continuous around the walk-in opening.
    let mut hero = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let f_front = hd + 0.14;
    let u_at = |r: f32| (r + hw) / width;
    let v_at = |y: f32| ((y1 - y) / height).clamp(0.0, 1.0);
    let hdr_y0 = (y0 + entrance.map_or(0.0, |e| e.clear_h)).max(y_art0);
    match entrance {
        None => {
            push_uv_quad(
                &mut hero,
                [
                    (pt(-hw, f_front, y_art0), [0.0, 1.0]),
                    (pt(hw, f_front, y_art0), [1.0, 1.0]),
                    (pt(hw, f_front, y1), [1.0, 0.0]),
                    (pt(-hw, f_front, y1), [0.0, 0.0]),
                ],
                n_fwd,
                n_right,
            );
        }
        Some(entrance) => {
            push_uv_quad(
                &mut hero,
                [
                    (pt(-hw, f_front, y_art0), [0.0, 1.0]),
                    (pt(entrance.r0, f_front, y_art0), [u_at(entrance.r0), 1.0]),
                    (pt(entrance.r0, f_front, y1), [u_at(entrance.r0), 0.0]),
                    (pt(-hw, f_front, y1), [0.0, 0.0]),
                ],
                n_fwd,
                n_right,
            );
            push_uv_quad(
                &mut hero,
                [
                    (pt(entrance.r1, f_front, y_art0), [u_at(entrance.r1), 1.0]),
                    (pt(hw, f_front, y_art0), [1.0, 1.0]),
                    (pt(hw, f_front, y1), [1.0, 0.0]),
                    (pt(entrance.r1, f_front, y1), [u_at(entrance.r1), 0.0]),
                ],
                n_fwd,
                n_right,
            );
            push_uv_quad(
                &mut hero,
                [
                    (
                        pt(entrance.r0, f_front, hdr_y0),
                        [u_at(entrance.r0), v_at(hdr_y0)],
                    ),
                    (
                        pt(entrance.r1, f_front, hdr_y0),
                        [u_at(entrance.r1), v_at(hdr_y0)],
                    ),
                    (pt(entrance.r1, f_front, y1), [u_at(entrance.r1), 0.0]),
                    (pt(entrance.r0, f_front, y1), [u_at(entrance.r0), 0.0]),
                ],
                n_fwd,
                n_right,
            );
        }
    }
    // Seamlessly fill the ground-level extension (`y0..y_art0`) with the bottom
    // storefront band of the hero texture (`v = 0.90..0.995`), re-tiled around
    // any walk-in entrance so doors & pinstripes run cleanly to the sidewalk!
    if facade_lift_m > 0.01 {
        let v_top = 0.91f32;
        let v_bot = 0.992f32;
        match entrance {
            None => {
                push_uv_quad(
                    &mut hero,
                    [
                        (pt(-hw, f_front, y0), [0.0, v_bot]),
                        (pt(hw, f_front, y0), [1.0, v_bot]),
                        (pt(hw, f_front, y_art0), [1.0, v_top]),
                        (pt(-hw, f_front, y_art0), [0.0, v_top]),
                    ],
                    n_fwd,
                    n_right,
                );
            }
            Some(entrance) => {
                push_uv_quad(
                    &mut hero,
                    [
                        (pt(-hw, f_front, y0), [0.0, v_bot]),
                        (pt(entrance.r0, f_front, y0), [u_at(entrance.r0), v_bot]),
                        (pt(entrance.r0, f_front, y_art0), [u_at(entrance.r0), v_top]),
                        (pt(-hw, f_front, y_art0), [0.0, v_top]),
                    ],
                    n_fwd,
                    n_right,
                );
                push_uv_quad(
                    &mut hero,
                    [
                        (pt(entrance.r1, f_front, y0), [u_at(entrance.r1), v_bot]),
                        (pt(hw, f_front, y0), [1.0, v_bot]),
                        (pt(hw, f_front, y_art0), [1.0, v_top]),
                        (pt(entrance.r1, f_front, y_art0), [u_at(entrance.r1), v_top]),
                    ],
                    n_fwd,
                    n_right,
                );
            }
        }
    }
    out.push(PropMesh::textured(
        hero,
        hero_texture,
        0.42,
        0.08,
        Vec3::ONE,
        false,
    ));

    (right, fwd, y0, y1, hd)
}

/// Ground-floor mall lobby spec for one landmark building, in the building's
/// local `(right, fwd, y)` frame.
#[derive(Clone, Copy)]
pub(super) struct MallLobby {
    pub(super) center: Vec2,
    pub(super) right: Vec2,
    pub(super) fwd: Vec2,
    /// Podium floor level (walk surface at the entrance).
    pub(super) y0: f32,
    /// Room extent across the facade.
    pub(super) r0: f32,
    pub(super) r1: f32,
    /// Room extent along the facade depth (`f1` = inner face of the front wall).
    pub(super) f0: f32,
    pub(super) f1: f32,
    /// Clear walk-in opening carried by the podium notch.
    pub(super) door_r0: f32,
    pub(super) door_r1: f32,
    pub(super) door_h: f32,
    /// Outer face of the front wall (portal dressing plane).
    pub(super) front_f: f32,
    /// Front extent of the floor slab when the entrance tunnel pierces the
    /// podium in front of the room (`None` = room only).
    pub(super) tunnel_f1: Option<f32>,
    /// Extra floor patch through a projecting entrance vestibule
    /// `(r0, r1, f0, f1)` (Metropolitan's tab tunnel).
    pub(super) tunnel_patch: Option<[f32; 4]>,
    /// Emissive tint of the mall-name sign strip.
    pub(super) sign_tint: Vec3,
    /// Board bottom height above `y0` and board back plane (local `f`).
    pub(super) sign_y: f32,
    pub(super) sign_f0: f32,
    /// Podium-interior rooms see the shell's inner faces as backfaces, so they
    /// carry their own front lining around the opening.
    pub(super) line_front: bool,
    /// How far the room walls reach below the floor (buried skirt for rooms
    /// standing on sloping terrain outside the podium envelope).
    pub(super) skirt: f32,
    /// Slim door jambs dressing a bare notch (TS/RM reuse existing portal
    /// piers instead).
    pub(super) add_jambs: bool,
    /// Raised platform that buries a terrain rise inside the room:
    /// `(r0, r1, f0, f1, height above floor)`.
    pub(super) cover: Option<[f32; 5]>,
}

/// Conservative total interior local-light budget for the 16 GB target (mall
/// lobbies + Apple Store + art museum lobby). Subway stations keep their own
/// distance-culled light set in `subway_line1::SubwayLine1::append_lights`.
pub const INTERIOR_LIGHT_BUDGET: usize = 24;

/// Converts a look-dev light anchor into the GPU forward/volumetric format.
pub(super) fn light_anchor_to_gpu(a: LampLightAnchor) -> engine_render::LocalLightGpu {
    engine_render::LocalLightGpu {
        pos_radius: [a.position.x, a.position.y, a.position.z, a.radius],
        color_int: [a.color.x, a.color.y, a.color.z, a.intensity],
    }
}

/// Local-light anchors for one covered mall lobby, computed from the same
/// local `(right, fwd, y)` frame the lobby geometry is built in. Kept
/// engine-agnostic so tests can check calibration and grounding without a GPU.
///
/// Three anchors per lobby (12 for the four Jiefangbei lobbies):
/// * warm promenade cove downlight under the ceiling;
/// * cool skylight-well bounce at the room centre;
/// * coral snack-island accent (or amber makeup vitrine when the snack bar is
///   clipped by a short room).
pub(super) fn mall_lobby_light_anchors(lobby: &MallLobby) -> Vec<LampLightAnchor> {
    let MallLobby {
        center,
        right,
        fwd,
        y0,
        r0,
        r1,
        f0,
        f1,
        ..
    } = *lobby;
    let ceil = y0 + 5.8;
    let rmid = 0.5 * (r0 + r1);
    let fmid = 0.5 * (f0 + f1);
    let aisle_half = ((r1 - r0) * 0.25).clamp(2.6, 4.4);
    let pt = |r: f32, f: f32, y: f32| {
        Vec3::new(
            center.x + right.x * r + fwd.x * f,
            y,
            center.y + right.y * r + fwd.y * f,
        )
    };
    let snack_r = rmid + (aisle_half * 0.28).min(1.1);
    let snack_f = fmid - 1.8;
    let makeup_r = rmid - (aisle_half * 0.28).min(1.1);
    let makeup_f = fmid + 3.0;
    let kiosk = if snack_f > f0 + 4.4 {
        LampLightAnchor {
            position: pt(snack_r, snack_f, y0 + 2.35),
            color: Vec3::new(1.0, 0.48, 0.38),
            radius: 7.5,
            intensity: 1.9,
        }
    } else {
        LampLightAnchor {
            position: pt(makeup_r, makeup_f, y0 + 2.35),
            color: Vec3::new(1.0, 0.72, 0.42),
            radius: 7.5,
            intensity: 1.8,
        }
    };
    vec![
        // Warm promenade cove downlight (amber track/soffit wash).
        LampLightAnchor {
            position: pt(rmid, fmid + 1.5, ceil - 1.05),
            color: Vec3::new(1.0, 0.82, 0.58),
            radius: 11.0,
            intensity: 2.6,
        },
        // Cool skylight-well bounce at the room centre.
        LampLightAnchor {
            position: pt(rmid, fmid, ceil - 0.55),
            color: Vec3::new(0.62, 0.82, 1.0),
            radius: 13.0,
            intensity: 2.2,
        },
        kiosk,
    ]
}

type LobbyLightEntry = (i32, i32, i32, Vec<LampLightAnchor>);

fn lobby_light_registry() -> &'static std::sync::Mutex<Vec<LobbyLightEntry>> {
    static REG: std::sync::OnceLock<std::sync::Mutex<Vec<LobbyLightEntry>>> =
        std::sync::OnceLock::new();
    REG.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Records one built lobby's light anchors (idempotent per lobby location, so
/// rebuilding `landmark_props()` never duplicates lights).
fn register_lobby_lights(lobby: &MallLobby) {
    let key = (
        (lobby.center.x * 10.0).round() as i32,
        (lobby.center.y * 10.0).round() as i32,
        (lobby.y0 * 10.0).round() as i32,
    );
    let anchors = mall_lobby_light_anchors(lobby);
    if let Ok(mut reg) = lobby_light_registry().lock() {
        if let Some(entry) = reg.iter_mut().find(|(x, y, z, _)| (*x, *y, *z) == key) {
            entry.3 = anchors;
        } else {
            reg.push((key.0, key.1, key.2, anchors));
        }
    }
}

/// Local-light anchors for every built mall lobby, sorted deterministically.
pub fn mall_interior_light_anchors() -> Vec<LampLightAnchor> {
    let mut out: Vec<LampLightAnchor> = lobby_light_registry()
        .lock()
        .map(|reg| reg.iter().flat_map(|e| e.3.iter().copied()).collect())
        .unwrap_or_default();
    out.sort_by(|a, b| {
        a.position
            .x
            .partial_cmp(&b.position.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.position
                    .z
                    .partial_cmp(&b.position.z)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(
                a.position
                    .y
                    .partial_cmp(&b.position.y)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    out
}

/// GPU-ready local lights for all covered interiors in the Chongqing slice:
/// mall lobbies (from the built `landmark_props()`), Apple Store cylinder and
/// the art museum lobby. Capped at [`INTERIOR_LIGHT_BUDGET`] for the 16 GB
/// target. Host patch request for I4: push these into `lights` inside the
/// `geography_cq::active()` branch of `app/render.rs::draw_frame`.
pub fn interior_lights() -> Vec<engine_render::LocalLightGpu> {
    let deck = plaza_deck();
    let mut anchors = mall_interior_light_anchors();
    anchors.extend(apple_store_light_anchors(deck));
    anchors.extend(art_museum_light_anchors(deck));
    anchors.truncate(INTERIOR_LIGHT_BUDGET);
    anchors.into_iter().map(light_anchor_to_gpu).collect()
}

/// Builds the enterable ground-floor lobby behind one landmark entrance:
/// polished floor slab, lit ceiling with recessed troughs, a column row, lit
/// shopfront units along both side walls, an info kiosk, two benches, escalator
/// hints up to a dark mezzanine lip, open sliding doors and the mall-name sign.
///
/// Every texture family here is a live destruction policy, so the room walls,
/// floor and furniture own real batch colliders and the player walks the same
/// pipeline as the plaza props.
pub(super) fn push_mall_lobby(out: &mut Vec<PropMesh>, lobby: &MallLobby) {
    let empty = || CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let MallLobby {
        center,
        right,
        fwd,
        y0,
        r0,
        r1,
        f0,
        f1,
        door_r0,
        door_r1,
        door_h,
        front_f,
        tunnel_f1,
        tunnel_patch,
        sign_tint,
        sign_y,
        sign_f0,
        line_front,
        skirt,
        add_jambs,
        cover,
    } = *lobby;
    let ceil = y0 + 5.8;
    let rmid = 0.5 * (r0 + r1);
    let fmid = 0.5 * (f0 + f1);
    let f_lo = f0 - 0.3;
    let f_hi = f1 + if line_front { 0.14 } else { 0.0 };
    let floor_hi = tunnel_f1.unwrap_or(f_hi);
    let room_w = r1 - r0;
    let aisle_half = (room_w * 0.25).clamp(2.6, 4.4);
    // Record this lobby's emissive light anchors for `interior_lights()`.
    register_lobby_lights(lobby);

    // High-contrast industrial-luxe palette: deep smoked charcoal shell +
    // glossy dark terrazzo floor + punchy emissive LED accents & spotlights.
    let mut floor = empty();
    let mut floor_trim = empty();
    let mut shell_dark = empty();
    let mut wall_accent = empty();
    let mut columns = empty();
    let mut bronze = empty();
    let mut wood = empty();
    let mut foliage = empty();
    let mut glass = empty();
    let mut esc_metal = empty();
    let mut door_metal = empty();
    let mut sign_dark = empty();
    let mut mall_sign = empty();

    // Emissive LED / lighting buckets (crisp visual contrast against dark shell).
    let mut led_spot = empty(); // warm crisp spotlight pucks & rails
    let mut led_amber = empty(); // luxury gold/amber cove & perfume glow
    let mut led_cyan = empty(); // electric cyan tech/beauty/escalator LEDs
    let mut led_coral = empty(); // trendy coral-magenta snack/boba neon
    let mut led_mint = empty(); // emerald-mint artisan tea/matcha accent
    let mut sky_glow = empty(); // cool deep-blue overhead skylight glow

    let b = |m: &mut CpuMesh, ra: f32, rb: f32, fa: f32, fb: f32, ya: f32, yb: f32, t: f32| {
        push_local_box(m, center, right, fwd, ra, rb, fa, fb, ya, yb, t);
    };

    // 1. Dark smoked terrazzo floor (rough 0.28 so LED strips reflect crisply)
    //    with glowing amber & cyan recessed promenade guide lines.
    b(&mut floor, r0, r1, f_lo, floor_hi, y0 - 1.2, y0 + 0.05, 3.0);
    if let Some([pr0, pr1, pf0, pf1]) = tunnel_patch {
        b(&mut floor, pr0, pr1, pf0, pf1, y0 - 1.2, y0 + 0.05, 3.0);
    }
    for side in [-1.0f32, 1.0] {
        let ir = rmid + side * (aisle_half + 0.14);
        if ir > r0 + 0.6 && ir < r1 - 0.6 {
            b(
                &mut floor_trim,
                ir - 0.20,
                ir + 0.20,
                f_lo + 1.0,
                f_hi - 0.4,
                y0 + 0.04,
                y0 + 0.064,
                2.0,
            );
            b(
                &mut led_amber,
                ir - 0.04,
                ir + 0.04,
                f_lo + 1.2,
                f_hi - 0.6,
                y0 + 0.058,
                y0 + 0.072,
                1.5,
            );
        }
    }
    // Crossway cyan threshold strip just inside the open doorway.
    b(
        &mut led_cyan,
        door_r0 + 0.1,
        door_r1 - 0.1,
        f_hi - 0.55,
        f_hi - 0.45,
        y0 + 0.055,
        y0 + 0.072,
        1.2,
    );

    // 2. Dark charcoal coffered ceiling, perimeter bulkheads, recessed
    //    electric-blue skylight well, track-light rails & puck spotlights.
    b(
        &mut shell_dark,
        r0 - 0.25,
        r1 + 0.25,
        f_lo,
        f_hi,
        ceil,
        ceil + 0.35,
        3.0,
    );
    let soffit_w = ((room_w - aisle_half * 2.0) * 0.5).max(1.2);
    b(
        &mut shell_dark,
        r0,
        r0 + soffit_w,
        f_lo,
        f_hi,
        ceil - 0.58,
        ceil,
        2.5,
    );
    b(
        &mut shell_dark,
        r1 - soffit_w,
        r1,
        f_lo,
        f_hi,
        ceil - 0.58,
        ceil,
        2.5,
    );

    // Recessed cool-blue skylight panel + dark steel cross-ribs overhead.
    let sky_f0 = f_lo + 2.0;
    let sky_f1 = f_hi - 1.6;
    if sky_f1 > sky_f0 + 3.0 {
        b(
            &mut sky_glow,
            rmid - aisle_half + 0.3,
            rmid + aisle_half - 0.3,
            sky_f0,
            sky_f1,
            ceil - 0.08,
            ceil - 0.01,
            2.0,
        );
        let mut rf = sky_f0 + 0.9;
        let mut rib_idx = 0usize;
        while rf < sky_f1 - 0.3 {
            b(
                &mut shell_dark,
                rmid - aisle_half + 0.2,
                rmid + aisle_half - 0.2,
                rf - 0.10,
                rf + 0.10,
                ceil - 0.30,
                ceil - 0.08,
                1.5,
            );
            // Alternate suspended warm-gold and electric-cyan LED light blades.
            let led_target = if rib_idx % 2 == 0 {
                &mut led_amber
            } else {
                &mut led_cyan
            };
            b(
                led_target,
                rmid - aisle_half + 0.9,
                rmid + aisle_half - 0.9,
                rf - 0.04,
                rf + 0.04,
                ceil - 0.36,
                ceil - 0.28,
                1.2,
            );
            rf += 2.6;
            rib_idx += 1;
        }
    }
    // Track-light rails flanking the promenade with bright white puck spotlights!
    for side in [-1.0f32, 1.0] {
        let tr = rmid + side * (aisle_half + 0.32);
        b(
            &mut shell_dark,
            tr - 0.07,
            tr + 0.07,
            f_lo + 0.8,
            f_hi - 0.8,
            ceil - 0.68,
            ceil - 0.58,
            1.2,
        );
        let mut sf = f_lo + 1.4;
        while sf < f_hi - 1.0 {
            // Track spotlight housing + glowing crisp white lens face.
            b(
                &mut bronze,
                tr - 0.09,
                tr + 0.09,
                sf - 0.09,
                sf + 0.09,
                ceil - 0.84,
                ceil - 0.68,
                1.0,
            );
            b(
                &mut led_spot,
                tr - 0.06,
                tr + 0.06,
                sf - 0.06,
                sf + 0.06,
                ceil - 0.87,
                ceil - 0.82,
                1.0,
            );
            sf += 2.2;
        }
    }

    // Ceiling cross bulkheads, recessed perimeter light coves and galvanized
    // HVAC supply ducts hanging under the soffits.
    {
        let mut bf = f_lo + 2.6;
        while bf < f_hi - 1.6 {
            b(
                &mut shell_dark,
                r0 + soffit_w - 0.12,
                r1 - soffit_w + 0.12,
                bf - 0.11,
                bf + 0.11,
                ceil - 0.44,
                ceil,
                2.0,
            );
            bf += 3.6;
        }
        if soffit_w > 1.6 {
            for side in [-1.0f32, 1.0] {
                let cr = if side < 0.0 {
                    r0 + soffit_w - 0.24
                } else {
                    r1 - soffit_w + 0.24
                };
                // Recessed cove lip + warm emissive cove tube under the soffit.
                b(
                    &mut shell_dark,
                    cr - 0.20,
                    cr + 0.20,
                    f_lo + 0.8,
                    f_hi - 1.0,
                    ceil - 0.66,
                    ceil - 0.58,
                    1.5,
                );
                b(
                    &mut led_amber,
                    cr - 0.10,
                    cr + 0.10,
                    f_lo + 1.0,
                    f_hi - 1.2,
                    ceil - 0.70,
                    ceil - 0.66,
                    1.0,
                );
                // Galvanized rectangular supply duct with hanger rods and
                // dark diffuser grilles along its underside.
                let duct_r = rmid + side * (aisle_half + soffit_w * 0.5);
                let (du0, du1) = (duct_r - 0.26, duct_r + 0.26);
                if du0 > r0 + 0.4 && du1 < r1 - 0.4 {
                    b(
                        &mut esc_metal,
                        du0,
                        du1,
                        f_lo + 1.2,
                        f_hi - 1.4,
                        ceil - 1.18,
                        ceil - 0.62,
                        2.0,
                    );
                    let mut hf = f_lo + 2.0;
                    while hf < f_hi - 1.6 {
                        for hr in [du0 + 0.06, du1 - 0.06] {
                            b(
                                &mut bronze,
                                hr - 0.025,
                                hr + 0.025,
                                hf - 0.025,
                                hf + 0.025,
                                ceil - 0.62,
                                ceil,
                                1.0,
                            );
                        }
                        b(
                            &mut sign_dark,
                            duct_r - 0.16,
                            duct_r + 0.16,
                            hf - 0.35,
                            hf + 0.35,
                            ceil - 1.21,
                            ceil - 1.17,
                            1.0,
                        );
                        hf += 3.4;
                    }
                }
            }
        }
    }

    // 3. Dark structural room walls (side + back + interior front lining).
    let skirt_y = y0 - skirt;
    b(
        &mut shell_dark,
        r0 - 0.25,
        r0,
        f_lo,
        f_hi,
        skirt_y,
        ceil,
        2.0,
    );
    b(
        &mut shell_dark,
        r1,
        r1 + 0.25,
        f_lo,
        f_hi,
        skirt_y,
        ceil,
        2.0,
    );
    b(
        &mut shell_dark,
        r0 - 0.25,
        r1 + 0.25,
        f0 - 0.3,
        f0,
        skirt_y,
        ceil,
        2.0,
    );
    if line_front {
        if door_r0 > r0 + 0.05 {
            b(
                &mut shell_dark,
                r0 - 0.25,
                door_r0,
                f1,
                f_hi,
                skirt_y,
                ceil,
                2.0,
            );
        }
        if door_r1 < r1 - 0.05 {
            b(
                &mut shell_dark,
                door_r1,
                r1 + 0.25,
                f1,
                f_hi,
                skirt_y,
                ceil,
                2.0,
            );
        }
        b(
            &mut shell_dark,
            door_r0,
            door_r1,
            f1,
            f_hi,
            y0 + door_h,
            ceil,
            2.0,
        );
    }

    // 4. Gunmetal colonnade piers with brass bases & glowing vertical edge LEDs.
    let col_r_off = aisle_half + 0.12;
    let mut cf = f0 + 3.4;
    while cf < f_hi - 2.2 {
        for side in [-1.0f32, 1.0] {
            let cr = rmid + side * col_r_off;
            if cr <= r0 + 1.8 || cr >= r1 - 1.8 {
                continue;
            }
            // Fluted-look shaft between stepped bronze base and capital.
            b(
                &mut columns,
                cr - 0.28,
                cr + 0.28,
                cf - 0.28,
                cf + 0.28,
                y0 + 0.34,
                ceil - 0.94,
                1.5,
            );
            // Two-tier base plinth + neck collar.
            b(
                &mut bronze,
                cr - 0.40,
                cr + 0.40,
                cf - 0.40,
                cf + 0.40,
                y0,
                y0 + 0.12,
                1.2,
            );
            b(
                &mut bronze,
                cr - 0.34,
                cr + 0.34,
                cf - 0.34,
                cf + 0.34,
                y0 + 0.12,
                y0 + 0.26,
                1.2,
            );
            b(
                &mut bronze,
                cr - 0.31,
                cr + 0.31,
                cf - 0.31,
                cf + 0.31,
                y0 + 0.26,
                y0 + 0.34,
                1.2,
            );
            // Two-tier capital + neck collar under the ceiling soffit.
            b(
                &mut bronze,
                cr - 0.31,
                cr + 0.31,
                cf - 0.31,
                cf + 0.31,
                ceil - 0.94,
                ceil - 0.86,
                1.2,
            );
            b(
                &mut bronze,
                cr - 0.36,
                cr + 0.36,
                cf - 0.36,
                cf + 0.36,
                ceil - 0.86,
                ceil - 0.70,
                1.2,
            );
            b(
                &mut bronze,
                cr - 0.42,
                cr + 0.42,
                cf - 0.42,
                cf + 0.42,
                ceil - 0.70,
                ceil - 0.56,
                1.2,
            );
            // Slim vertical accent LED tube facing the center aisle.
            let lr = cr - side * 0.30;
            b(
                &mut led_amber,
                lr - 0.03,
                lr + 0.03,
                cf - 0.04,
                cf + 0.04,
                y0 + 0.44,
                ceil - 1.02,
                1.0,
            );
        }
        cf += 5.4;
    }

    // 5. Dense, varied small storefronts along BOTH walls:
    //    - 0: Cosmetics / Perfume boutique (warm-gold 3-tier backlit shelves)
    //    - 1: Tech / Phone store (crisp electric-cyan wall lightbox + counter)
    //    - 2: Snack / Boba / Street-Food stall (coral-magenta neon awning + menu)
    //    - 3: Artisan Tea / Matcha bar (emerald-mint canopy + wood counter)
    for side in 0..2 {
        let face_r = if side == 0 { r0 } else { r1 };
        let dir = if side == 0 { 1.0 } else { -1.0 };
        let count = (((f_hi - f_lo - 1.8) / 3.4).floor() as usize).clamp(4, 6);
        let pitch = (f_hi - f_lo - 1.8) / count as f32;
        for i in 0..count {
            let kind = (i + side * 2) % 4;
            let u0 = f_lo + 0.9 + i as f32 * pitch;
            let u1 = u0 + pitch - 0.35;
            let at = |d: f32| {
                let a = face_r + dir * d;
                a
            };
            let ra = |d0: f32, d1: f32| (at(d0).min(at(d1)), at(d0).max(at(d1)));

            // Dark framing pilasters + overhead fascia box.
            let (p0, p1) = ra(0.02, 0.44);
            b(&mut wall_accent, p0, p1, u0, u0 + 0.24, y0, y0 + 3.85, 1.5);
            b(&mut wall_accent, p0, p1, u1 - 0.24, u1, y0, y0 + 3.85, 1.5);
            let (h0, h1) = ra(0.02, 0.56);
            b(&mut shell_dark, h0, h1, u0, u1, y0 + 3.20, y0 + 3.95, 1.5);

            // Overhead glowing storefront fascia sign tailored to shop kind.
            let (s0, s1) = ra(0.54, 0.62);
            match kind {
                0 => b(
                    &mut led_amber,
                    s0,
                    s1,
                    u0 + 0.28,
                    u1 - 0.28,
                    y0 + 3.36,
                    y0 + 3.74,
                    1.2,
                ),
                1 => b(
                    &mut led_cyan,
                    s0,
                    s1,
                    u0 + 0.28,
                    u1 - 0.28,
                    y0 + 3.36,
                    y0 + 3.74,
                    1.2,
                ),
                2 => b(
                    &mut led_coral,
                    s0,
                    s1,
                    u0 + 0.28,
                    u1 - 0.28,
                    y0 + 3.36,
                    y0 + 3.74,
                    1.2,
                ),
                _ => b(
                    &mut led_mint,
                    s0,
                    s1,
                    u0 + 0.28,
                    u1 - 0.28,
                    y0 + 3.36,
                    y0 + 3.74,
                    1.2,
                ),
            }

            // Projecting blade sign perpendicular to the wall at the shop edge.
            let (bl0, bl1) = ra(0.08, 0.92);
            b(
                &mut sign_dark,
                bl0,
                bl1,
                u0 - 0.05,
                u0 + 0.03,
                y0 + 2.42,
                y0 + 3.02,
                1.0,
            );
            let blade = match kind {
                0 => &mut led_amber,
                1 => &mut led_cyan,
                2 => &mut led_coral,
                _ => &mut led_mint,
            };
            b(
                blade,
                bl0 + 0.05,
                bl1 - 0.05,
                u0 - 0.06,
                u0 - 0.04,
                y0 + 2.52,
                y0 + 2.92,
                1.0,
            );

            // Recessed shop-type-specific interior buildout!
            let (bg0, bg1) = ra(0.02, 0.10);
            let (ct0, ct1) = ra(0.45, 1.05);
            match kind {
                0 => {
                    // Cosmetics / Perfume: 3 warm-gold backlit horizontal display shelves.
                    for sh in [1.05f32, 1.78, 2.50] {
                        b(
                            &mut led_amber,
                            bg0,
                            bg1,
                            u0 + 0.30,
                            u1 - 0.30,
                            y0 + sh,
                            y0 + sh + 0.10,
                            1.2,
                        );
                    }
                    // Recessed kick-plate, bronze body, overhanging brushed top.
                    let (kt0, kt1) = ra(0.50, 1.02);
                    b(
                        &mut sign_dark,
                        kt0,
                        kt1,
                        u0 + 0.42,
                        u1 - 0.42,
                        y0,
                        y0 + 0.12,
                        1.0,
                    );
                    b(
                        &mut bronze,
                        ct0,
                        ct1,
                        u0 + 0.35,
                        u1 - 0.35,
                        y0 + 0.12,
                        y0 + 0.96,
                        1.2,
                    );
                    let (tt0, tt1) = ra(0.41, 1.11);
                    b(
                        &mut esc_metal,
                        tt0,
                        tt1,
                        u0 + 0.31,
                        u1 - 0.31,
                        y0 + 0.96,
                        y0 + 1.02,
                        1.2,
                    );
                    b(
                        &mut glass,
                        bg0,
                        bg1 + 0.26,
                        u0 + 0.24,
                        u1 - 0.24,
                        y0 + 0.15,
                        y0 + 3.20,
                        1.5,
                    );
                }
                1 => {
                    // Tech / Phone Store: big glowing cool-cyan wall screen + sleek counter.
                    b(
                        &mut led_cyan,
                        bg0,
                        bg1,
                        u0 + 0.32,
                        u1 - 0.32,
                        y0 + 0.85,
                        y0 + 2.85,
                        1.5,
                    );
                    let (kt0, kt1) = ra(0.50, 1.00);
                    b(
                        &mut sign_dark,
                        kt0,
                        kt1,
                        u0 + 0.46,
                        u1 - 0.46,
                        y0,
                        y0 + 0.12,
                        1.0,
                    );
                    b(
                        &mut columns,
                        ct0,
                        ct1,
                        u0 + 0.40,
                        u1 - 0.40,
                        y0 + 0.12,
                        y0 + 0.88,
                        1.2,
                    );
                    let (tt0, tt1) = ra(0.40, 1.12);
                    b(
                        &mut esc_metal,
                        tt0,
                        tt1,
                        u0 + 0.34,
                        u1 - 0.34,
                        y0 + 0.88,
                        y0 + 0.94,
                        1.2,
                    );
                    b(
                        &mut led_spot,
                        tt0 + 0.02,
                        tt1 - 0.02,
                        u0 + 0.38,
                        u1 - 0.38,
                        y0 + 0.94,
                        y0 + 0.965,
                        1.0,
                    );
                }
                2 => {
                    // Snack / Boba Stall: coral overhanging awning + warm backlit menu + wood counter.
                    let (aw0, aw1) = ra(0.08, 1.18);
                    b(
                        &mut shell_dark,
                        aw0,
                        aw1,
                        u0 + 0.12,
                        u1 - 0.12,
                        y0 + 2.98,
                        y0 + 3.20,
                        1.5,
                    );
                    b(
                        &mut led_coral,
                        aw0,
                        aw1,
                        u0 + 0.18,
                        u1 - 0.18,
                        y0 + 2.92,
                        y0 + 2.99,
                        1.2,
                    );
                    b(
                        &mut led_amber,
                        bg0,
                        bg1,
                        u0 + 0.34,
                        u1 - 0.34,
                        y0 + 1.55,
                        y0 + 2.65,
                        1.2,
                    );
                    let (kt0, kt1) = ra(0.50, 1.00);
                    b(
                        &mut sign_dark,
                        kt0,
                        kt1,
                        u0 + 0.34,
                        u1 - 0.34,
                        y0,
                        y0 + 0.12,
                        1.0,
                    );
                    b(
                        &mut wood,
                        ct0,
                        ct1,
                        u0 + 0.26,
                        u1 - 0.26,
                        y0 + 0.12,
                        y0 + 1.04,
                        1.2,
                    );
                    let (tt0, tt1) = ra(0.40, 1.12);
                    b(
                        &mut esc_metal,
                        tt0,
                        tt1,
                        u0 + 0.20,
                        u1 - 0.20,
                        y0 + 1.04,
                        y0 + 1.10,
                        1.2,
                    );
                }
                _ => {
                    // Artisan Tea / Matcha Bar: mint vertical portal LEDs + warm wood bar.
                    b(
                        &mut led_mint,
                        p1 - 0.04,
                        p1 + 0.04,
                        u0 + 0.24,
                        u0 + 0.30,
                        y0 + 0.12,
                        y0 + 3.18,
                        1.0,
                    );
                    b(
                        &mut led_mint,
                        p1 - 0.04,
                        p1 + 0.04,
                        u1 - 0.30,
                        u1 - 0.24,
                        y0 + 0.12,
                        y0 + 3.18,
                        1.0,
                    );
                    let (kt0, kt1) = ra(0.50, 1.00);
                    b(
                        &mut sign_dark,
                        kt0,
                        kt1,
                        u0 + 0.36,
                        u1 - 0.36,
                        y0,
                        y0 + 0.12,
                        1.0,
                    );
                    b(
                        &mut wood,
                        ct0,
                        ct1,
                        u0 + 0.28,
                        u1 - 0.28,
                        y0 + 0.12,
                        y0 + 1.02,
                        1.2,
                    );
                    let (tt0, tt1) = ra(0.40, 1.12);
                    b(
                        &mut esc_metal,
                        tt0,
                        tt1,
                        u0 + 0.22,
                        u1 - 0.22,
                        y0 + 1.02,
                        y0 + 1.08,
                        1.2,
                    );
                    b(
                        &mut led_spot,
                        bg0,
                        bg1,
                        u0 + 0.36,
                        u1 - 0.36,
                        y0 + 1.75,
                        y0 + 2.55,
                        1.2,
                    );
                }
            }
        }
    }

    // 6. Central Promenade Island Kiosks (offset for lively circulation!):
    //    (A) Makeup & Skincare Island Kiosk (warm gold backlit vitrine + mirror towers + floating halo)
    let mk_r = rmid - (aisle_half * 0.28).min(1.1);
    let mk_f = fmid + 3.0;
    b(
        &mut shell_dark,
        mk_r - 1.55,
        mk_r + 1.55,
        mk_f - 0.90,
        mk_f + 0.90,
        y0,
        y0 + 0.18,
        1.2,
    );
    b(
        &mut wall_accent,
        mk_r - 1.48,
        mk_r + 1.48,
        mk_f - 0.82,
        mk_f + 0.82,
        y0 + 0.18,
        y0 + 0.96,
        1.2,
    );
    // Warm-gold glowing recessed vitrine band around the makeup kiosk base.
    b(
        &mut led_amber,
        mk_r - 1.52,
        mk_r + 1.52,
        mk_f - 0.86,
        mk_f + 0.86,
        y0 + 0.36,
        y0 + 0.62,
        1.2,
    );
    // Overhanging brushed-steel counter top.
    b(
        &mut esc_metal,
        mk_r - 1.60,
        mk_r + 1.60,
        mk_f - 0.94,
        mk_f + 0.94,
        y0 + 0.96,
        y0 + 1.06,
        1.2,
    );
    b(
        &mut glass,
        mk_r - 1.42,
        mk_r + 1.42,
        mk_f - 0.78,
        mk_f + 0.78,
        y0 + 1.06,
        y0 + 1.26,
        1.2,
    );
    // Stepped tester display plinths with warm backlit tops on the glass deck.
    for (pr, ph) in [(-0.42f32, 0.22f32), (0.0, 0.34), (0.42, 0.26)] {
        b(
            &mut sign_dark,
            mk_r + pr - 0.18,
            mk_r + pr + 0.18,
            mk_f - 0.20,
            mk_f + 0.20,
            y0 + 1.26,
            y0 + 1.26 + ph,
            1.0,
        );
        b(
            &mut led_amber,
            mk_r + pr - 0.14,
            mk_r + pr + 0.14,
            mk_f - 0.16,
            mk_f + 0.16,
            y0 + 1.26 + ph,
            y0 + 1.26 + ph + 0.04,
            1.0,
        );
    }
    // Two upright glowing mirror / tester display towers on the makeup counter.
    for dr in [-0.85f32, 0.85] {
        b(
            &mut bronze,
            mk_r + dr - 0.22,
            mk_r + dr + 0.22,
            mk_f - 0.10,
            mk_f + 0.10,
            y0 + 1.00,
            y0 + 1.92,
            1.0,
        );
        b(
            &mut led_spot,
            mk_r + dr - 0.17,
            mk_r + dr + 0.17,
            mk_f - 0.13,
            mk_f + 0.13,
            y0 + 1.12,
            y0 + 1.82,
            1.0,
        );
    }
    // Floating glowing halo canopy suspended by 4 thin gunmetal rods.
    for dr in [-1.35f32, 1.35] {
        for df in [-0.68f32, 0.68] {
            b(
                &mut bronze,
                mk_r + dr - 0.025,
                mk_r + dr + 0.025,
                mk_f + df - 0.025,
                mk_f + df + 0.025,
                y0 + 3.05,
                ceil - 0.12,
                1.0,
            );
        }
    }
    b(
        &mut shell_dark,
        mk_r - 1.58,
        mk_r + 1.58,
        mk_f - 0.88,
        mk_f + 0.88,
        y0 + 2.95,
        y0 + 3.12,
        1.2,
    );
    b(
        &mut led_cyan,
        mk_r - 1.60,
        mk_r + 1.60,
        mk_f - 0.90,
        mk_f + 0.90,
        y0 + 2.86,
        y0 + 2.95,
        1.2,
    );

    //    (B) Snack / Coffee / Boba Island Bar (warm wood counter + coral menu neon + pendants + stools)
    let sn_r = rmid + (aisle_half * 0.28).min(1.1);
    let sn_f = fmid - 1.8;
    if sn_f > f0 + 4.4 {
        // Recessed dark kick-plate under the wood bar body.
        b(
            &mut sign_dark,
            sn_r - 1.56,
            sn_r + 1.56,
            sn_f - 0.72,
            sn_f + 0.72,
            y0,
            y0 + 0.12,
            1.0,
        );
        b(
            &mut wood,
            sn_r - 1.65,
            sn_r + 1.65,
            sn_f - 0.80,
            sn_f + 0.80,
            y0 + 0.12,
            y0 + 1.06,
            1.2,
        );
        // Overhanging brushed-steel counter top.
        b(
            &mut esc_metal,
            sn_r - 1.72,
            sn_r + 1.72,
            sn_f - 0.86,
            sn_f + 0.86,
            y0 + 1.06,
            y0 + 1.12,
            1.2,
        );
        b(
            &mut led_coral,
            sn_r - 1.68,
            sn_r + 1.68,
            sn_f - 0.82,
            sn_f + 0.82,
            y0 + 0.82,
            y0 + 0.92,
            1.2,
        );
        b(
            &mut glass,
            sn_r - 1.40,
            sn_r - 0.10,
            sn_f + 0.35,
            sn_f + 0.78,
            y0 + 1.06,
            y0 + 1.52,
            1.0,
        );
        // Hanging pendant menu boxes on thin rods above the snack island.
        for dr in [-0.95f32, 0.95] {
            b(
                &mut bronze,
                sn_r + dr - 0.025,
                sn_r + dr + 0.025,
                sn_f - 0.025,
                sn_f + 0.025,
                y0 + 2.95,
                ceil - 0.12,
                1.0,
            );
            b(
                &mut led_coral,
                sn_r + dr - 0.58,
                sn_r + dr + 0.58,
                sn_f - 0.10,
                sn_f + 0.10,
                y0 + 2.52,
                y0 + 2.95,
                1.2,
            );
        }
        // Two compact high-top seating stools right beside the snack bar.
        for dr in [-2.15f32, 2.15] {
            b(
                &mut bronze,
                sn_r + dr - 0.16,
                sn_r + dr + 0.16,
                sn_f - 0.16,
                sn_f + 0.16,
                y0,
                y0 + 0.68,
                1.0,
            );
            b(
                &mut wood,
                sn_r + dr - 0.24,
                sn_r + dr + 0.24,
                sn_f - 0.24,
                sn_f + 0.24,
                y0 + 0.68,
                y0 + 0.76,
                1.0,
            );
        }
    }

    //    (C) Mobile retail kiosk cart with four-post canopy near the rear of
    //        the promenade (kick recess, castor wheels, canopy LED, sign board).
    let cart_r = rmid;
    let cart_f = fmid - 4.8;
    if cart_f - 0.75 > f0 + 0.8 && cart_f + 0.75 < f_hi - 2.0 {
        b(
            &mut sign_dark,
            cart_r - 0.62,
            cart_r + 0.62,
            cart_f - 0.34,
            cart_f + 0.34,
            y0 + 0.10,
            y0 + 0.16,
            1.0,
        );
        b(
            &mut wood,
            cart_r - 0.68,
            cart_r + 0.68,
            cart_f - 0.38,
            cart_f + 0.38,
            y0 + 0.16,
            y0 + 0.94,
            1.0,
        );
        b(
            &mut esc_metal,
            cart_r - 0.74,
            cart_r + 0.74,
            cart_f - 0.42,
            cart_f + 0.42,
            y0 + 0.94,
            y0 + 1.00,
            1.0,
        );
        for wr in [-0.52f32, 0.52] {
            for wf in [-0.26f32, 0.26] {
                b(
                    &mut sign_dark,
                    cart_r + wr - 0.07,
                    cart_r + wr + 0.07,
                    cart_f + wf - 0.05,
                    cart_f + wf + 0.05,
                    y0,
                    y0 + 0.10,
                    1.0,
                );
            }
        }
        for pr in [-0.62f32, 0.62] {
            for pf in [-0.34f32, 0.34] {
                b(
                    &mut bronze,
                    cart_r + pr - 0.035,
                    cart_r + pr + 0.035,
                    cart_f + pf - 0.035,
                    cart_f + pf + 0.035,
                    y0 + 1.00,
                    y0 + 2.32,
                    1.0,
                );
            }
        }
        b(
            &mut shell_dark,
            cart_r - 0.80,
            cart_r + 0.80,
            cart_f - 0.52,
            cart_f + 0.52,
            y0 + 2.32,
            y0 + 2.44,
            1.0,
        );
        b(
            &mut led_amber,
            cart_r - 0.66,
            cart_r + 0.66,
            cart_f - 0.40,
            cart_f + 0.40,
            y0 + 2.26,
            y0 + 2.32,
            1.0,
        );
        b(
            &mut sign_dark,
            cart_r - 0.70,
            cart_r + 0.70,
            cart_f + 0.50,
            cart_f + 0.56,
            y0 + 2.06,
            y0 + 2.32,
            1.0,
        );
        b(
            &mut led_coral,
            cart_r - 0.64,
            cart_r + 0.64,
            cart_f + 0.56,
            cart_f + 0.59,
            y0 + 2.10,
            y0 + 2.28,
            1.0,
        );
    }

    // 7. Lounge planters with dark-green foliage & warm-wood benches.
    for side in [-1.0f32, 1.0] {
        let br = rmid + side * (aisle_half - 1.15).max(1.2);
        let bf = fmid + 0.4;
        b(
            &mut wall_accent,
            br - 0.56,
            br + 0.56,
            bf - 0.56,
            bf + 0.56,
            y0,
            y0 + 0.50,
            1.2,
        );
        b(
            &mut foliage,
            br - 0.42,
            br + 0.42,
            bf - 0.42,
            bf + 0.42,
            y0 + 0.50,
            y0 + 1.02,
            1.2,
        );
        b(
            &mut foliage,
            br - 0.24,
            br + 0.24,
            bf - 0.24,
            bf + 0.24,
            y0 + 1.02,
            y0 + 1.48,
            1.2,
        );
        // Illuminated base halo under the planter.
        b(
            &mut led_mint,
            br - 0.58,
            br + 0.58,
            bf - 0.58,
            bf + 0.58,
            y0 + 0.04,
            y0 + 0.10,
            1.0,
        );
    }

    // 8. Twin sloped escalators: proper tread/riser steps with cyan nosing
    //    strips, a continuous sloped truss, sloped glass balustrades with
    //    rubber handrails and skirt LED rails, rising to a warm-amber-edged
    //    mezzanine.
    let mezz_y = y0 + 2.85;
    let mezz_f = f0 + 1.35;
    let esc_steps = 16usize;
    let esc_run = 5.0f32;
    let esc_step_f = esc_run / esc_steps as f32;
    let esc_step_y = (mezz_y - y0) / esc_steps as f32;
    let right3 = Vec3::new(right.x, 0.0, right.y);
    let fwd3 = Vec3::new(fwd.x, 0.0, fwd.y);
    let lp = |r: f32, f: f32, y: f32| {
        Vec3::new(
            center.x + right.x * r + fwd.x * f,
            y,
            center.y + right.y * r + fwd.y * f,
        )
    };
    for rr in [rmid - 1.55, rmid + 1.55] {
        // Continuous sloped truss mass under the steps.
        push_sloped_bar(
            &mut shell_dark,
            lp(rr, mezz_f + 0.22, y0 + 0.50),
            lp(rr, mezz_f + esc_run - 0.22, mezz_y - 0.48),
            0.50,
            right3,
        );
        for s in 0..esc_steps {
            let sf0 = mezz_f + s as f32 * esc_step_f;
            let top = mezz_y - s as f32 * esc_step_y;
            // Thin tread slab.
            b(
                &mut esc_metal,
                rr - 0.56,
                rr + 0.56,
                sf0,
                sf0 + esc_step_f + 0.025,
                top - 0.05,
                top,
                1.2,
            );
            // Riser plate under the back edge of the tread.
            b(
                &mut shell_dark,
                rr - 0.54,
                rr + 0.54,
                sf0 - 0.025,
                sf0 + 0.025,
                top - esc_step_y,
                top - 0.05,
                1.2,
            );
            // Recessed cyan nosing strip along the tread front edge.
            b(
                &mut led_cyan,
                rr - 0.54,
                rr + 0.54,
                sf0 + esc_step_f - 0.035,
                sf0 + esc_step_f + 0.005,
                top,
                top + 0.008,
                1.0,
            );
        }
        // Continuous sloped glass balustrades on both sides, with brushed
        // skirt rails, cyan LED guide strips and dark rubber handrails.
        for dr in [-0.62f32, 0.62] {
            let br = rr + dr;
            let bot_a = lp(br, mezz_f + 0.06, y0 + 0.12);
            let bot_b = lp(br, mezz_f + esc_run - 0.06, mezz_y + 0.12);
            let top_a = bot_a + Vec3::Y * 0.98;
            let top_b = bot_b + Vec3::Y * 0.98;
            push_uv_quad(
                &mut glass,
                [
                    (bot_a, [0.0, 0.0]),
                    (bot_b, [esc_run, 0.0]),
                    (top_b, [esc_run, 0.98]),
                    (top_a, [0.0, 0.98]),
                ],
                right3,
                fwd3,
            );
            push_uv_quad(
                &mut glass,
                [
                    (bot_b, [0.0, 0.0]),
                    (bot_a, [esc_run, 0.0]),
                    (top_a, [esc_run, 0.98]),
                    (top_b, [0.0, 0.98]),
                ],
                -right3,
                fwd3,
            );
            push_sloped_bar(&mut esc_metal, bot_a, bot_b, 0.055, right3);
            let inward = right3 * (dr.signum() * -0.05);
            push_sloped_bar(
                &mut led_cyan,
                bot_a + Vec3::Y * 0.11 + inward,
                bot_b + Vec3::Y * 0.11 + inward,
                0.018,
                right3,
            );
            push_sloped_bar(&mut shell_dark, top_a, top_b, 0.06, right3);
        }
    }
    b(
        &mut shell_dark,
        r0 + 0.4,
        r1 - 0.4,
        f0 - 0.25,
        mezz_f,
        mezz_y - 0.28,
        mezz_y + 0.06,
        2.0,
    );
    b(
        &mut led_amber,
        r0 + 0.5,
        r1 - 0.5,
        mezz_f - 0.04,
        mezz_f + 0.06,
        mezz_y - 0.28,
        mezz_y - 0.14,
        1.5,
    );
    b(
        &mut glass,
        r0 + 0.5,
        r1 - 0.5,
        mezz_f - 0.08,
        mezz_f - 0.02,
        mezz_y + 0.06,
        mezz_y + 1.08,
        1.5,
    );
    b(
        &mut bronze,
        r0 + 0.5,
        r1 - 0.5,
        mezz_f - 0.10,
        mezz_f,
        mezz_y + 1.06,
        mezz_y + 1.14,
        1.2,
    );

    // Terrain-rise cover platform.
    if let Some([cr0, cr1, cf0, cf1, ch]) = cover {
        b(&mut shell_dark, cr0, cr1, cf0, cf1, y0, y0 + ch, 2.0);
    }

    // Hanging wayfinding sign boxes suspended from the ceiling on bronze rods,
    // plus a freestanding directory totem near the entrance.
    {
        let room_len = f_hi - f_lo;
        for (idx, frac) in [0.34f32, 0.66].into_iter().enumerate() {
            let sf = f_lo + room_len * frac;
            if sf < f0 + 2.0 || sf > f_hi - 2.2 {
                continue;
            }
            for dr in [-0.72f32, 0.72] {
                b(
                    &mut bronze,
                    rmid + dr - 0.025,
                    rmid + dr + 0.025,
                    sf - 0.025,
                    sf + 0.025,
                    ceil - 0.94,
                    ceil - 0.10,
                    1.0,
                );
            }
            b(
                &mut sign_dark,
                rmid - 0.86,
                rmid + 0.86,
                sf - 0.06,
                sf + 0.06,
                ceil - 1.42,
                ceil - 0.94,
                1.5,
            );
            let face = if idx == 0 {
                &mut led_cyan
            } else {
                &mut led_amber
            };
            b(
                face,
                rmid - 0.78,
                rmid + 0.78,
                sf - 0.075,
                sf - 0.06,
                ceil - 1.34,
                ceil - 1.02,
                1.0,
            );
            b(
                face,
                rmid - 0.78,
                rmid + 0.78,
                sf + 0.06,
                sf + 0.075,
                ceil - 1.34,
                ceil - 1.02,
                1.0,
            );
        }
        let totem_r = rmid - aisle_half + 0.42;
        let totem_f = f_hi - 1.25;
        if totem_r > r0 + 0.5 && totem_f > f0 + 1.5 {
            b(
                &mut bronze,
                totem_r - 0.22,
                totem_r + 0.22,
                totem_f - 0.22,
                totem_f + 0.22,
                y0,
                y0 + 0.12,
                1.0,
            );
            b(
                &mut sign_dark,
                totem_r - 0.19,
                totem_r + 0.19,
                totem_f - 0.19,
                totem_f + 0.19,
                y0 + 0.12,
                y0 + 2.18,
                1.0,
            );
            b(
                &mut led_spot,
                totem_r + 0.19,
                totem_r + 0.215,
                totem_f - 0.14,
                totem_f + 0.14,
                y0 + 1.05,
                y0 + 1.95,
                1.0,
            );
        }
    }

    // 9. Wide, 100% OPEN walk-in portal framing (zero blocking glass doors!).
    b(
        &mut door_metal,
        door_r0 - 0.16,
        door_r1 + 0.16,
        front_f - 0.44,
        front_f + 0.16,
        y0 + door_h - 0.14,
        y0 + door_h + 0.06,
        1.2,
    );
    if add_jambs {
        for (ja, jb) in [(door_r0 - 0.22, door_r0), (door_r1, door_r1 + 0.22)] {
            b(
                &mut door_metal,
                ja,
                jb,
                front_f - 0.16,
                front_f + 0.22,
                y0,
                y0 + door_h + 0.26,
                1.2,
            );
        }
    }
    b(
        &mut sign_dark,
        door_r0 - 0.35,
        door_r1 + 0.35,
        sign_f0,
        sign_f0 + 0.18,
        y0 + sign_y,
        y0 + sign_y + 0.36,
        1.5,
    );
    b(
        &mut mall_sign,
        door_r0 + 0.05,
        door_r1 - 0.05,
        sign_f0 + 0.18,
        sign_f0 + 0.22,
        y0 + sign_y + 0.08,
        y0 + sign_y + 0.28,
        1.5,
    );

    // v0.3.1 WS-P0F: polished `terrazzo_interior` floor (2.4 m tile with 1.2 m
    // brass divider strips); the ground stack supplies macro variation, seams
    // and world-space tile projection, so no noisy enamel speckle remains.
    out.push(PropMesh::textured(
        floor,
        archetypes::GROUND_TERRAZZO_INTERIOR,
        0.28,
        0.08,
        Vec3::new(0.30, 0.31, 0.33),
        false,
    ));
    out.push(PropMesh::textured(
        floor_trim,
        "cq_painted_metal",
        0.40,
        0.45,
        Vec3::new(0.10, 0.11, 0.13),
        false,
    ));
    out.push(PropMesh::textured(
        shell_dark,
        "cq_painted_metal",
        0.62,
        0.15,
        Vec3::new(0.11, 0.12, 0.15),
        false,
    ));
    out.push(PropMesh::textured(
        wall_accent,
        "cq_painted_metal",
        0.52,
        0.25,
        Vec3::new(0.20, 0.22, 0.26),
        false,
    ));
    out.push(PropMesh::textured(
        columns,
        "cq_painted_metal",
        0.46,
        0.35,
        Vec3::new(0.24, 0.26, 0.30),
        false,
    ));
    out.push(PropMesh::textured(
        bronze,
        "cq_metal_column",
        0.28,
        0.88,
        Vec3::new(0.76, 0.60, 0.34),
        false,
    ));
    out.push(PropMesh::textured(
        wood,
        "cq_monument_granite",
        0.62,
        0.0,
        Vec3::new(0.54, 0.34, 0.20),
        false,
    ));
    out.push(PropMesh::textured(
        foliage,
        "cq_monument_granite",
        0.88,
        0.0,
        Vec3::new(0.18, 0.38, 0.20),
        false,
    ));
    out.push(PropMesh::textured(
        glass,
        "cq_apple_glass",
        0.06,
        0.22,
        Vec3::new(0.45, 0.62, 0.72),
        true,
    ));
    out.push(PropMesh::textured(
        esc_metal,
        "cq_apple_metal",
        0.26,
        0.88,
        Vec3::new(0.55, 0.58, 0.62),
        false,
    ));
    out.push(PropMesh::textured(
        door_metal,
        "cq_painted_metal",
        0.42,
        0.65,
        Vec3::new(0.14, 0.14, 0.16),
        false,
    ));
    out.push(PropMesh::textured(
        sign_dark,
        "cq_painted_metal",
        0.40,
        0.40,
        Vec3::new(0.08, 0.08, 0.09),
        false,
    ));
    out.push(PropMesh::textured(
        mall_sign,
        "cq_lamp_enamel",
        0.22,
        0.0,
        sign_tint,
        false,
    ));

    // Contrasty emissive LEDs & track spotlights.
    out.push(PropMesh::textured(
        led_spot,
        "cq_lamp_enamel",
        0.20,
        0.0,
        Vec3::new(2.40, 2.32, 2.15),
        false,
    ));
    out.push(PropMesh::textured(
        led_amber,
        "cq_lamp_enamel",
        0.20,
        0.0,
        Vec3::new(2.35, 1.48, 0.55),
        false,
    ));
    out.push(PropMesh::textured(
        led_cyan,
        "cq_lamp_enamel",
        0.20,
        0.0,
        Vec3::new(0.45, 1.85, 2.35),
        false,
    ));
    out.push(PropMesh::textured(
        led_coral,
        "cq_lamp_enamel",
        0.20,
        0.0,
        Vec3::new(2.25, 0.55, 1.25),
        false,
    ));
    out.push(PropMesh::textured(
        led_mint,
        "cq_lamp_enamel",
        0.20,
        0.0,
        Vec3::new(0.55, 2.05, 1.28),
        false,
    ));
    out.push(PropMesh::textured(
        sky_glow,
        "cq_lamp_enamel",
        0.22,
        0.0,
        Vec3::new(0.35, 0.78, 1.35),
        false,
    ));
}

/// One dignified granite entrance flight in front of a hero-mall portal.
///
/// The flight descends along `+fwd` from the portal threshold — tread tops
/// stepping down from `y_top` at `f_head` to `y_base` at `f_foot` — spanning
/// `r0..r1` across the landmark's local frame. The treads are a solid stepped
/// mass sunk to `mass_base` (the monument-stair construction), so the flight
/// reads as terracing rather than a floating plank, and a stone cheek
/// balustrade flanks each side for the full run. `landing_m` lays a level
/// apron at the foot where the approach ground is flat; zero skips it.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_entrance_flight(
    out: &mut Vec<PropMesh>,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    r0: f32,
    r1: f32,
    f_head: f32,
    f_foot: f32,
    y_top: f32,
    y_base: f32,
    mass_base: f32,
    cheek_m: f32,
    landing_m: f32,
) {
    let rise = y_top - y_base;
    let run = f_foot - f_head;
    if rise <= 0.05 || run <= 0.05 {
        return;
    }
    let count = (rise / crate::city_chunks::cq_street_contract::STAIR_RISE_M)
        .ceil()
        .max(1.0) as usize;
    let riser = rise / count as f32;
    let tread = run / count as f32;
    debug_assert!(
        tread >= crate::city_chunks::cq_street_contract::STAIR_MIN_TREAD_M - 1e-4,
        "entrance flight builds {tread:.3} m treads",
    );
    let mut flight = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    for step in 0..count {
        let top = y_top - riser * (step + 1) as f32;
        let f0 = f_head + tread * step as f32;
        let f1 = f_head + tread * (step + 1) as f32;
        // Stepped mass across the full width, balustrade strips included.
        push_local_box(
            &mut flight,
            center,
            right,
            fwd,
            r0 - cheek_m,
            r1 + cheek_m,
            f0,
            f1,
            mass_base,
            top,
            2.0,
        );
        // Low stone balustrade riding each flank of the mass.
        for (c0, c1) in [(r0 - cheek_m, r0), (r1, r1 + cheek_m)] {
            push_local_box(
                &mut flight,
                center,
                right,
                fwd,
                c0,
                c1,
                f0,
                f1,
                top - 0.12,
                top + 0.58,
                2.0,
            );
        }
    }
    if landing_m > 0.0 {
        push_local_box(
            &mut flight,
            center,
            right,
            fwd,
            r0 - cheek_m - 0.3,
            r1 + cheek_m + 0.3,
            f_foot,
            f_foot + landing_m,
            mass_base,
            y_base + 0.02,
            2.0,
        );
        for (c0, c1) in [
            (r0 - cheek_m - 0.3, r0 - cheek_m),
            (r1 + cheek_m, r1 + cheek_m + 0.3),
        ] {
            push_local_box(
                &mut flight,
                center,
                right,
                fwd,
                c0,
                c1,
                f_foot,
                f_foot + landing_m,
                y_base - 0.12,
                y_base + 0.60,
                2.0,
            );
        }
    }
    out.push(PropMesh::textured(
        flight,
        archetypes::GROUND_GRANITE_SLABS,
        0.78,
        0.0,
        Vec3::new(0.47, 0.47, 0.46),
        false,
    ));
}

/// The 嘉陵江滨江路 steep-alley flight, rebuilt as steps.
///
/// The metamap carries the alley as a `steep_alley` service pair whose uphill
/// node sits at the 嘉陵江滨江路 elevated deck level ([412.49, 22.0, 134.27])
/// and whose downhill node is the riverside walk at [402.45, 6.26, 133.49] —
/// a 156 % climb the compiled street document never carried, so the slope had
/// no steps at all and the deck's corner slab was the only surface there. The
/// flight below is that lane rebuilt with the street kit's own riser/tread
/// rules: a solid granite stepped mass (it is its own hillside retaining
/// structure, sunk well below the field) with low stone kerbs flanking the
/// 2.6 m alley. Its head runs up to the deck's embankment-shoulder edge at
/// x=414 (`cq_roads::collect_trims` trims the deck there), so the top tread
/// lands on the road end and the whole flight lies open in the notch below.
///
/// The abutment blocks rebuild the embankment shoulder the deck end should
/// have landed on: the deck was compiled flat to its end station, so its
/// corner hung over the alley as a free-floating slab. The shoulder blocks sit
/// wholly under the kept deck (or north of the notch, above the QA sightline),
/// so they carry the road end without walling off the view down the flight.
pub(super) fn steep_alley_stairs() -> Vec<PropMesh> {
    pub(super) const LANE_HEAD: Vec3 = Vec3::new(412.49, 22.0, 134.27);
    pub(super) const FOOT: Vec3 = Vec3::new(402.45, 6.26, 133.49);
    // Only the authored site: the metamap lane whose run matches this pair.
    let authored = metamap().lanes.iter().any(|lane| {
        lane.class == crate::metamap::schema::RoadClass::SteepAlley
            && lane.control_points.len() >= 2
            && Vec3::from_array(lane.control_points[0]).distance(LANE_HEAD) < 0.6
            && Vec3::from_array(*lane.control_points.last().unwrap()).distance(FOOT) < 0.6
    });
    if !authored {
        return Vec::new();
    }
    // The flight runs from the deck's shoulder edge (x=414, the lane direction
    // carried 1.5 m further up-hill) down to the riverside walk.
    let lane_dir = Vec2::new(FOOT.x - LANE_HEAD.x, FOOT.z - LANE_HEAD.z).normalize_or_zero();
    let climb = -lane_dir; // up-hill unit vector (toward the deck edge)
    let HEAD = Vec3::new(
        414.0,
        LANE_HEAD.y,
        LANE_HEAD.z + (414.0 - LANE_HEAD.x) * (climb.y / climb.x),
    );
    let flat = Vec2::new(FOOT.x - HEAD.x, FOOT.z - HEAD.z);
    let run = flat.length();
    let rise = FOOT.y - HEAD.y;
    if run < 1.0 || rise.abs() < 1.0 {
        return Vec::new();
    }
    let fwd = flat / run;
    let right = Vec2::new(fwd.y, -fwd.x);
    let count = (rise.abs() / crate::city_chunks::cq_street_contract::STAIR_RISE_M)
        .ceil()
        .max(1.0) as usize;
    let tread = run / count as f32;
    assert!(
        tread >= crate::city_chunks::cq_street_contract::STAIR_MIN_TREAD_M - 1e-4,
        "steep-alley flight would build {tread:.3} m treads over {run:.2} m of run",
    );
    let mut flight = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let half = 1.3f32;
    // The mass sinks below every nearby field reading, so the flight stands as
    // its own terraced retaining wall instead of floating over the ground.
    let mass_base = 2.8f32;
    for step in 0..count {
        let top = HEAD.y - (HEAD.y - FOOT.y) * (step + 1) as f32 / count as f32;
        let f0 = tread * step as f32;
        let f1 = tread * (step + 1) as f32;
        // Stepped mass across the full alley width, kerb strips included.
        push_local_box(
            &mut flight,
            Vec2::new(HEAD.x, HEAD.z),
            right,
            fwd,
            -half - 0.35,
            half + 0.35,
            f0,
            f1,
            mass_base,
            top,
            2.0,
        );
        // Low stone kerbs riding each flank.
        for sign in [-1.0f32, 1.0] {
            let (c0, c1) = if sign < 0.0 {
                (-half - 0.35, -half)
            } else {
                (half, half + 0.35)
            };
            push_local_box(
                &mut flight,
                Vec2::new(HEAD.x, HEAD.z),
                right,
                fwd,
                c0,
                c1,
                f0,
                f1,
                top - 0.12,
                top + 0.45,
                2.0,
            );
        }
    }
    let mut out = vec![
        // v0.3.1 WS-P0F: the steep-alley flight is stepped stone paving.
        PropMesh::textured(
            flight,
            archetypes::GROUND_GRANITE_SLABS,
            0.86,
            0.0,
            Vec3::new(0.45, 0.45, 0.44),
            false,
        ),
    ];
    // Embankment shoulder carrying the deck end. The notch (z 132.3..136.0,
    // west of the deck edge at x=414) leaves the flight open to the sky; the
    // shoulder blocks sit wholly under the kept deck, or north of the notch
    // where the QA sightline passes above them, so they never wall off the
    // view down the flight.
    let mut shoulder = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let shoulder_top = 21.96f32;
    axis_box(
        &mut shoulder,
        Vec3::new(409.4, 2.8, 128.8),
        Vec3::new(417.4, shoulder_top, 132.3),
    );
    axis_box(
        &mut shoulder,
        Vec3::new(414.0, 2.8, 132.3),
        Vec3::new(417.4, shoulder_top, 141.0),
    );
    out.push(PropMesh::textured(
        shoulder,
        archetypes::GROUND_CONCRETE_PAVERS,
        0.86,
        0.0,
        Vec3::new(0.45, 0.45, 0.44),
        false,
    ));
    out
}
