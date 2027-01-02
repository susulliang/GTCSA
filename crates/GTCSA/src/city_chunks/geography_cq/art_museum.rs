//! Chongqing Art Museum (`重庆美术馆`) red-cube & ticou landmark.

use super::*;

/// The 4 iconic shopping-mall landmarks enclosing 解放碑 square with solid 3D
/// architectural blocks matching the Google Maps CBD layout and street photos:
/// 1. Times Square — merged onto tower `412612144` SW face next to Apple Store
///    (leaving Minquan Rd / 民族路 towards Chaotianmen completely open!)
/// 2. 金鹰财富中心 (Eagle Fortune Mall) — East
/// 3. SE Corner Mall (Rolex / ABC Bank / Colorful Glass / Corner LED) — South/SE
/// 4. 重百大楼 (Chongqing Department Store) — West/SW
/// Iconic Chongqing Art Museum / Guotai Arts Center (重庆美术馆 / 国泰艺术中心).
///
/// Positioned behind Times Square / Apple Store next to the Metropolitan Plaza
/// twin semicircular hotel towers (`262, 598`). Features both signature sides
/// from the reference photographs:
/// - Entrance facade (`+fwd`): grand stepped vermilion red portal arch with a
///   broad stone staircase, flanking staggered hollow red picture-frame cubes
///   enclosing dark reflective glass windows, and raised white roofline signage.
/// - Cantilevered wing (`-fwd` / sides / crown): dramatic 10-layer interlocking
///   red & charcoal-black *ticou* ("crisscrossed chopsticks") cantilevered steel
///   beam lattice flaring outward toward the roof, with rooftop mechanical
///   penthouses and tall dark steel support columns.
/// Official placement saved from the Chongqing Map Editor (`--editor-cq`, v0.2.22).
pub(super) const ART_MUSEUM_CENTER: Vec2 = Vec2::new(307.0, 539.3962);
/// Authored yaw of the red-cube landmark (radians).
pub(super) const ART_MUSEUM_YAW_RAD: f32 = -1.768359;

/// Local `(fwd, right)` horizontal frame of the art museum.
pub(super) fn art_museum_frame() -> (Vec2, Vec2) {
    let (sy, cy) = ART_MUSEUM_YAW_RAD.sin_cos();
    let fwd = Vec2::new(sy, cy);
    (fwd, Vec2::new(fwd.y, -fwd.x))
}

/// Lowest terrain height under the art museum footprint (podium base level).
pub(super) fn art_museum_base_y(deck: f32) -> f32 {
    let (fwd, right) = art_museum_frame();
    let center = ART_MUSEUM_CENTER;
    let mut y0 = deck;
    for &(cr, cf) in &[
        (-16.0, -13.0),
        (16.0, -13.0),
        (16.0, 13.0),
        (-16.0, 13.0),
        (0.0, 0.0),
    ] {
        let wx = center.x + right.x * cr + fwd.x * cf;
        let wz = center.y + right.y * cr + fwd.y * cf;
        y0 = y0.min(terrain_y(wx, wz));
    }
    y0
}

/// Local-light anchors for the art museum lobby behind the recessed glass
/// curtain wall: a warm gallery glow at the lobby centre and a softer portal
/// spill washing the top landing of the entrance staircase.
pub(super) fn art_museum_light_anchors(deck: f32) -> Vec<LampLightAnchor> {
    let (fwd, right) = art_museum_frame();
    let center = ART_MUSEUM_CENTER;
    let y0 = art_museum_base_y(deck);
    let pt = |r: f32, f: f32, y: f32| {
        Vec3::new(
            center.x + right.x * r + fwd.x * f,
            y,
            center.y + right.y * r + fwd.y * f,
        )
    };
    vec![
        LampLightAnchor {
            position: pt(0.0, 11.3, y0 + 4.1),
            color: Vec3::new(1.0, 0.80, 0.56),
            radius: 12.0,
            intensity: 2.3,
        },
        LampLightAnchor {
            position: pt(0.0, 14.2, y0 + 4.4),
            color: Vec3::new(1.0, 0.86, 0.66),
            radius: 10.0,
            intensity: 1.6,
        },
    ]
}

pub(super) fn chongqing_art_museum(deck: f32) -> Vec<PropMesh> {
    let center = ART_MUSEUM_CENTER;
    let (fwd, right) = art_museum_frame();
    let y0 = art_museum_base_y(deck);

    let mut red = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut red_cap = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut black = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // v0.3.1 WS-P0F: the grand entrance staircase is its own `granite_slabs`
    // ground zone so the treads read as honed stone at 1.2 m slab scale.
    let mut steps_mesh = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut sign_white = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // v0.3.1 WS-P3C: recessed lobby behind the glass curtain wall.
    let mut lobby_floor = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut lobby_wall = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut glow = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // 1. Dark granite podium plinth (deep 10 m foundation skirt so no corner floats)
    push_local_box(
        &mut stone,
        center,
        right,
        fwd,
        -17.0,
        17.0,
        -13.5,
        12.5,
        y0 - 10.0,
        y0 + 2.2,
        3.0,
    );

    // 1b. Paved granite plaza apron flush around the museum base so the
    //     landmark never sits in a bare black bowl (deep 8 m skirt keeps every
    //     edge grounded on the surrounding hillside).
    push_local_box(
        &mut stone,
        center,
        right,
        fwd,
        -27.0,
        27.0,
        -24.0,
        28.0,
        y0 - 8.0,
        y0 + 0.04,
        2.4,
    );

    // 2. Broad grand stone entrance staircase (`+fwd`, 12 crisp steps)
    let steps = 12usize;
    let step_run = 0.45f32;
    let step_rise = 2.2 / steps as f32;
    for k in 0..steps {
        let f_back = 12.5 + k as f32 * step_run;
        let f_front = f_back + step_run + 0.02;
        let top_y = y0 + 2.2 - k as f32 * step_rise;
        push_local_box(
            &mut steps_mesh,
            center,
            right,
            fwd,
            -5.6,
            5.6,
            f_back,
            f_front,
            y0 - 0.8,
            top_y,
            2.0,
        );
    }
    // Dark steel stair cheek balustrades
    for side in [-1.0f32, 1.0] {
        let r0 = if side > 0.0 { 5.6 } else { -6.1 };
        let r1 = r0 + 0.5;
        push_local_box(
            &mut black,
            center,
            right,
            fwd,
            r0,
            r1,
            12.3,
            18.0,
            y0 - 0.5,
            y0 + 2.9,
            2.0,
        );
    }

    // 3. Central dark obsidian structural core & recessed reflective glass lobby
    push_local_box(
        &mut black,
        center,
        right,
        fwd,
        -13.2,
        13.2,
        -10.0,
        10.2,
        y0 + 2.2,
        y0 + 18.8,
        4.0,
    );
    // Tall dark glass curtain wall recessed 2 m behind the grand entrance
    // portal, opening a shallow lobby behind it.
    push_local_box(
        &mut glass,
        center,
        right,
        fwd,
        -5.1,
        5.1,
        12.35,
        12.45,
        y0 + 2.2,
        y0 + 13.8,
        2.5,
    );
    // Subtle dark steel glass mullions across the lobby wall
    for mr in [-3.4f32, -1.7, 0.0, 1.7, 3.4] {
        push_local_box(
            &mut black,
            center,
            right,
            fwd,
            mr - 0.06,
            mr + 0.06,
            12.45,
            12.57,
            y0 + 2.2,
            y0 + 13.8,
            1.0,
        );
    }
    // v0.3.1 WS-P3C: recessed gallery lobby behind the glass — polished
    // terrazzo floor at the staircase landing, warm stone back/side lining,
    // dark ceiling soffit with emissive light coves, info desk and a lit
    // display plinth.
    let lobby_ceil = y0 + 5.8;
    push_local_box(
        &mut lobby_floor,
        center,
        right,
        fwd,
        -5.2,
        5.2,
        10.15,
        12.45,
        y0 + 2.19,
        y0 + 2.23,
        2.4,
    );
    push_local_box(
        &mut lobby_wall,
        center,
        right,
        fwd,
        -5.2,
        5.2,
        10.12,
        10.24,
        y0 + 2.23,
        lobby_ceil,
        2.5,
    );
    for side in [-1.0f32, 1.0] {
        let wr0 = if side < 0.0 { -5.2 } else { 5.08 };
        push_local_box(
            &mut lobby_wall,
            center,
            right,
            fwd,
            wr0,
            wr0 + 0.12,
            10.24,
            12.35,
            y0 + 2.23,
            lobby_ceil,
            2.0,
        );
    }
    push_local_box(
        &mut black,
        center,
        right,
        fwd,
        -5.2,
        5.2,
        10.15,
        12.45,
        lobby_ceil,
        lobby_ceil + 0.18,
        2.0,
    );
    push_local_box(
        &mut black,
        center,
        right,
        fwd,
        -5.2,
        5.2,
        10.2,
        12.35,
        lobby_ceil + 0.18,
        y0 + 13.8,
        3.0,
    );
    // Recessed ceiling light coves + backlit gallery wall wash.
    for lr in [-3.4f32, -1.2, 1.2, 3.4] {
        push_local_box(
            &mut glow,
            center,
            right,
            fwd,
            lr - 0.14,
            lr + 0.14,
            10.5,
            12.0,
            lobby_ceil - 0.07,
            lobby_ceil,
            1.0,
        );
    }
    push_local_box(
        &mut glow,
        center,
        right,
        fwd,
        -4.4,
        4.4,
        10.24,
        10.30,
        y0 + 4.55,
        y0 + 4.75,
        1.5,
    );
    // Info desk (dark body, stone top) + low lit display plinth.
    push_local_box(
        &mut black,
        center,
        right,
        fwd,
        -2.6,
        -0.6,
        11.1,
        11.7,
        y0 + 2.23,
        y0 + 3.32,
        1.2,
    );
    push_local_box(
        &mut stone,
        center,
        right,
        fwd,
        -2.68,
        -0.52,
        11.05,
        11.75,
        y0 + 3.32,
        y0 + 3.40,
        1.2,
    );
    push_local_box(
        &mut stone,
        center,
        right,
        fwd,
        1.4,
        2.6,
        11.2,
        11.8,
        y0 + 2.23,
        y0 + 3.05,
        1.0,
    );
    push_local_box(
        &mut glow,
        center,
        right,
        fwd,
        1.55,
        2.45,
        11.72,
        11.78,
        y0 + 2.5,
        y0 + 2.95,
        1.0,
    );

    // 4. Tall dark charcoal steel support columns under the cantilevered wings
    for &cr in &[-15.0f32, -10.5, 10.5, 15.0] {
        for &cf in &[-11.5f32, -5.0, 2.0, 8.5] {
            push_local_box(
                &mut black,
                center,
                right,
                fwd,
                cr - 0.45,
                cr + 0.45,
                cf - 0.45,
                cf + 0.45,
                y0 - 2.0,
                y0 + 16.5,
                2.0,
            );
        }
    }

    // 5. SIDE 1 (`+fwd`): Stepped Vermilion Red Cubes Entrance Facade (Photo 3)
    //    Grand central recessed portal arch (3 concentric stepped red frames)
    for step in 0..3 {
        let s = step as f32;
        let thick = 0.82;
        let f_front = 14.8 - s * 1.15;
        let f_back = f_front - 1.35;
        let r_outer = 6.9 - s * 0.65;
        let y_top = 18.2 - s * 0.72;
        // Left jamb
        push_local_box(
            &mut red,
            center,
            right,
            fwd,
            -r_outer,
            -r_outer + thick,
            f_back,
            f_front,
            y0 + 2.0,
            y0 + y_top,
            2.5,
        );
        // Right jamb
        push_local_box(
            &mut red,
            center,
            right,
            fwd,
            r_outer - thick,
            r_outer,
            f_back,
            f_front,
            y0 + 2.0,
            y0 + y_top,
            2.5,
        );
        // Top header lintel
        push_local_box(
            &mut red,
            center,
            right,
            fwd,
            -r_outer,
            r_outer,
            f_back,
            f_front,
            y0 + y_top - thick,
            y0 + y_top,
            2.5,
        );
    }

    // Helper: emit a hollow cantilevered vermilion red picture-frame cube
    // enclosing a recessed dark reflective glass window pane.
    let mut push_red_cube = |r0: f32, r1: f32, f_back: f32, f_front: f32, y_b: f32, y_t: f32| {
        let wt = 0.56f32;
        // Top & bottom slabs
        push_local_box(
            &mut red,
            center,
            right,
            fwd,
            r0,
            r1,
            f_back,
            f_front,
            y_t - wt,
            y_t,
            2.5,
        );
        push_local_box(
            &mut red,
            center,
            right,
            fwd,
            r0,
            r1,
            f_back,
            f_front,
            y_b,
            y_b + wt,
            2.5,
        );
        // Left & right walls
        push_local_box(
            &mut red,
            center,
            right,
            fwd,
            r0,
            r0 + wt,
            f_back,
            f_front,
            y_b + wt,
            y_t - wt,
            2.5,
        );
        push_local_box(
            &mut red,
            center,
            right,
            fwd,
            r1 - wt,
            r1,
            f_back,
            f_front,
            y_b + wt,
            y_t - wt,
            2.5,
        );
        // Recessed dark reflective glass window inside the cube frame
        let gf = f_back + 0.65;
        push_local_box(
            &mut glass,
            center,
            right,
            fwd,
            r0 + wt,
            r1 - wt,
            gf,
            gf + 0.25,
            y_b + wt,
            y_t - wt,
            2.5,
        );
    };

    // Flanking staggered hollow red cubes (left & right wings, 3 rows high)
    // Bottom row
    push_red_cube(-16.4, -7.2, 8.8, 14.3, y0 + 2.4, y0 + 8.1);
    push_red_cube(7.2, 13.8, 9.0, 14.9, y0 + 2.4, y0 + 8.3);
    push_red_cube(13.6, 17.6, 8.4, 13.6, y0 + 2.4, y0 + 7.9);
    // Middle row (staggered outward/inward)
    push_red_cube(-14.2, -7.0, 9.2, 13.4, y0 + 8.3, y0 + 13.6);
    push_red_cube(7.0, 12.6, 9.2, 14.2, y0 + 8.5, y0 + 13.8);
    push_red_cube(12.8, 18.2, 8.6, 14.6, y0 + 8.1, y0 + 13.4);
    // Top row
    push_red_cube(-12.2, -6.8, 9.4, 12.8, y0 + 13.8, y0 + 18.4);
    push_red_cube(6.8, 11.4, 9.4, 13.5, y0 + 14.0, y0 + 18.5);
    push_red_cube(11.6, 16.8, 9.0, 13.8, y0 + 13.6, y0 + 18.3);

    // Raised white/silver roofline signage bars ("重庆美术馆 / Chongqing Art Museum")
    for k in 0..5 {
        let rr = -4.2 + k as f32 * 2.1;
        push_local_box(
            &mut sign_white,
            center,
            right,
            fwd,
            rr - 0.68,
            rr + 0.68,
            13.6,
            14.1,
            y0 + 19.3,
            y0 + 21.1,
            1.0,
        );
    }
    // Lower subtitle bar
    push_local_box(
        &mut sign_white,
        center,
        right,
        fwd,
        -4.9,
        4.9,
        13.65,
        14.05,
        y0 + 18.55,
        y0 + 19.1,
        1.0,
    );

    // 6. SIDE 2 (`-fwd`, sides & crown): Dramatic Stacked Crisscrossed "Chopsticks"
    //    (10 interlocking cantilevered red & charcoal-black steel beam layers
    //    flaring outward as they rise — traditional *ticou* lattice, Photos 1 & 2!)
    let layers = 10usize;
    let base_y = y0 + 7.2;
    let layer_h = 1.68f32;
    let beam_h = 0.78f32;
    let beam_w = 0.86f32;
    for l in 0..layers {
        let t = l as f32 / (layers - 1) as f32;
        let ly0 = base_y + l as f32 * layer_h;
        let ly1 = ly0 + beam_h;
        // Flare dramatically wider toward the top (inverted-pyramid silhouette!)
        let flare = 10.5 + t * 13.0;
        let is_red = l >= layers - 3 || l % 2 == 0;
        let target = if is_red { &mut red } else { &mut black };

        // Beams running along `fwd` (extending far out the `-fwd` chopsticks facade)
        let n_r = 9usize;
        for i in 0..n_r {
            let frac = (i as f32 / (n_r - 1) as f32) * 2.0 - 1.0;
            let br = frac * (11.8 + t * 6.5);
            // Deterministic staggered cantilever tips so it reads organic like Photos 1 & 2
            let wave = ((l * 7 + i * 13) % 5) as f32 * 0.95;
            let f_back = -(flare + wave);
            let f_front = 7.8 + ((l + i) % 3) as f32 * 0.4;
            push_local_box(
                target,
                center,
                right,
                fwd,
                br - beam_w * 0.5,
                br + beam_w * 0.5,
                f_back,
                f_front,
                ly0,
                ly1,
                2.5,
            );
            // Recessed bright crimson end-cap accent on protruding red cantilevers
            if is_red {
                push_local_box(
                    &mut red_cap,
                    center,
                    right,
                    fwd,
                    br - beam_w * 0.34,
                    br + beam_w * 0.34,
                    f_back - 0.14,
                    f_back + 0.02,
                    ly0 + 0.14,
                    ly1 - 0.14,
                    1.0,
                );
            }
        }

        // Beams running orthogonally along `right` (criss-crossing the layer below/above)
        let n_f = 7usize;
        let cross_y0 = ly0 + beam_h + 0.04;
        let cross_y1 = cross_y0 + beam_h * 0.92;
        let cross_target = if !is_red { &mut red } else { &mut black };
        for j in 0..n_f {
            let frac = j as f32 / (n_f - 1) as f32;
            let bf = -(flare * 0.85) + frac * (flare * 0.85 + 7.2);
            let wave = ((l * 11 + j * 5) % 4) as f32 * 1.1;
            let r_len = 13.5 + t * 8.5 + wave;
            push_local_box(
                cross_target,
                center,
                right,
                fwd,
                -r_len,
                r_len,
                bf - beam_w * 0.5,
                bf + beam_w * 0.5,
                cross_y0,
                cross_y1,
                2.5,
            );
            if !is_red {
                for end_r in [-r_len, r_len] {
                    let er0 = if end_r < 0.0 {
                        end_r - 0.14
                    } else {
                        end_r - 0.02
                    };
                    let er1 = er0 + 0.16;
                    push_local_box(
                        &mut red_cap,
                        center,
                        right,
                        fwd,
                        er0,
                        er1,
                        bf - beam_w * 0.34,
                        bf + beam_w * 0.34,
                        cross_y0 + 0.14,
                        cross_y1 - 0.14,
                        1.0,
                    );
                }
            }
        }
    }

    // 7. Rooftop dark-slate concrete mechanical penthouses nestled inside the lattice (Photo 1)
    let roof_y = base_y + layers as f32 * layer_h;
    push_local_box(
        &mut stone,
        center,
        right,
        fwd,
        -6.5,
        -1.5,
        -4.5,
        1.5,
        roof_y - 2.0,
        roof_y + 2.6,
        2.5,
    );
    push_local_box(
        &mut black,
        center,
        right,
        fwd,
        1.2,
        6.8,
        -6.0,
        0.2,
        roof_y - 2.0,
        roof_y + 3.2,
        2.5,
    );

    // v0.3.1 WS-P0F: split the podium/penthouse stone into its horizontal deck
    // faces (`granite_pavers_running_bond` ground zone) and its vertical walls
    // (legacy per-face granite so the facade relief keeps its UV projection).
    let (stone_deck, stone_walls) = {
        let mut deck = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut walls = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        for tri in stone.indices.chunks_exact(3) {
            let v0 = stone.verts[tri[0] as usize];
            let v1 = stone.verts[tri[1] as usize];
            let v2 = stone.verts[tri[2] as usize];
            let up = Vec3::from(v0.normal).y > 0.5
                && Vec3::from(v1.normal).y > 0.5
                && Vec3::from(v2.normal).y > 0.5;
            let target = if up { &mut deck } else { &mut walls };
            let base = target.verts.len() as u32;
            target.verts.push(v0);
            target.verts.push(v1);
            target.verts.push(v2);
            target
                .indices
                .extend_from_slice(&[base, base + 1, base + 2]);
        }
        (deck, walls)
    };
    let mut steps_mesh = steps_mesh;
    let mut stone_deck = stone_deck;
    let mut stone_walls = stone_walls;
    for part in [
        &mut steps_mesh,
        &mut stone_deck,
        &mut stone_walls,
        &mut lobby_floor,
        &mut lobby_wall,
        &mut glow,
    ] {
        repair_winding(part);
    }
    reproject_uvs(&mut steps_mesh, 1.2);
    reproject_uvs(&mut stone_deck, 2.4);
    reproject_uvs(&mut stone_walls, 3.0);
    reproject_uvs(&mut lobby_floor, 2.4);
    reproject_uvs(&mut lobby_wall, 2.5);
    reproject_uvs(&mut glow, 1.5);

    // Note: pass `destructible: false` and explicit solid red/charcoal tints
    // so every face renders crisp and vermilion red with zero unintended culling.
    vec![
        // Iconic saturated vermilion red exterior frames & cantilevered chopsticks beams
        PropMesh::textured(
            red,
            "cq_stone_cladding_red",
            0.44,
            0.08,
            Vec3::new(0.95, 0.14, 0.10),
            false,
        ),
        // Slightly brighter recessed red cantilever end-caps for strong rim definition
        PropMesh::textured(
            red_cap,
            "cq_stone_cladding_red",
            0.36,
            0.12,
            Vec3::new(1.05, 0.24, 0.15),
            false,
        ),
        // Deep charcoal-black steel beams, columns & stair balustrades
        PropMesh::textured(
            black,
            "cq_lamp_enamel",
            0.42,
            0.65,
            Vec3::new(0.08, 0.09, 0.10),
            false,
        ),
        // Dark reflective curtain glass inside lobby & cube windows
        PropMesh::textured(
            glass,
            "cq_glass_tower_blue",
            0.09,
            0.38,
            Vec3::new(0.14, 0.22, 0.28),
            false,
        ),
        // v0.3.1 WS-P0F: entrance staircase treads bind the `granite_slabs`
        // ground set; the podium/penthouse horizontal deck binds
        // `granite_pavers_running_bond`; vertical stone keeps the legacy family.
        PropMesh::textured(
            steps_mesh,
            archetypes::GROUND_GRANITE_SLABS,
            0.80,
            0.0,
            Vec3::new(0.48, 0.46, 0.44),
            false,
        ),
        PropMesh::textured(
            stone_deck,
            archetypes::GROUND_GRANITE_PAVERS_RUNNING_BOND,
            0.84,
            0.0,
            Vec3::new(0.46, 0.44, 0.42),
            false,
        ),
        PropMesh::textured(
            stone_walls,
            "cq_plaza_granite",
            0.84,
            0.0,
            Vec3::new(0.48, 0.46, 0.44),
            false,
        ),
        // Crisp brushed white roofline signage ("重庆美术馆 / Chongqing Art Museum")
        PropMesh::textured(
            sign_white,
            "cq_lamp_enamel",
            0.25,
            0.2,
            Vec3::new(1.18, 1.18, 1.20),
            false,
        ),
        // v0.3.1 WS-P3C: lobby terrazzo floor, warm stone lining, emissive coves.
        PropMesh::textured(
            lobby_floor,
            archetypes::GROUND_TERRAZZO_INTERIOR,
            0.30,
            0.05,
            Vec3::new(0.36, 0.33, 0.30),
            false,
        ),
        PropMesh::textured(
            lobby_wall,
            "cq_monument_granite",
            0.56,
            0.0,
            Vec3::new(0.74, 0.63, 0.51),
            false,
        ),
        PropMesh::textured(
            glow,
            "cq_lamp_enamel",
            0.22,
            0.0,
            Vec3::new(2.00, 1.55, 1.05),
            false,
        ),
    ]
}
