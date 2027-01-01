//! Raffles City Chongqing (`来福士广场`) custom 8-tower sail landmark & 300 m
//! "Crystal" skybridge emitted into walled-city chunk `(9, -2)`.

use engine_render::mesh::CpuMesh;
use glam::{Vec2, Vec3};

/// Emits an oriented quad guaranteeing outward normal orientation against
/// `outward_dir` (zero extra textures, immune to basis handedness).
fn rc_push_quad(
    mesh: &mut CpuMesh,
    a: Vec3,
    mut b: Vec3,
    c: Vec3,
    mut d: Vec3,
    outward_dir: Vec3,
    uv_scale: f32,
) {
    let mut n = (b - a).cross(c - a).normalize_or_zero();
    if n.dot(outward_dir) < 0.0 {
        std::mem::swap(&mut b, &mut d);
        n = -n;
    }
    let u_len = (b - a).length() / uv_scale;
    let v_len = (d - a).length() / uv_scale;
    let base = mesh.verts.len() as u32;
    let push_v = |m: &mut CpuMesh, p: Vec3, uv: [f32; 2]| {
        m.verts.push(engine_render::mesh::Vertex {
            pos: p.to_array(),
            normal: n.to_array(),
            uv,
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
    };
    push_v(mesh, a, [0.0, 0.0]);
    push_v(mesh, b, [u_len, 0.0]);
    push_v(mesh, c, [u_len, v_len]);
    push_v(mesh, d, [0.0, v_len]);
    mesh.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Emits an oriented box aligned to `(tangent, outward, up)` into `mesh`.
#[allow(clippy::too_many_arguments)]
fn rc_push_box(
    mesh: &mut CpuMesh,
    center: Vec3,
    t: Vec3,
    n: Vec3,
    u: Vec3,
    ht: f32,
    hn: f32,
    hu: f32,
    uv_scale: f32,
) {
    let c = |st: f32, sn: f32, su: f32| center + t * (st * ht) + n * (sn * hn) + u * (su * hu);
    rc_push_quad(
        mesh,
        c(-1.0, 1.0, -1.0),
        c(1.0, 1.0, -1.0),
        c(1.0, 1.0, 1.0),
        c(-1.0, 1.0, 1.0),
        n,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(1.0, -1.0, -1.0),
        c(-1.0, -1.0, -1.0),
        c(-1.0, -1.0, 1.0),
        c(1.0, -1.0, 1.0),
        -n,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(1.0, 1.0, -1.0),
        c(1.0, -1.0, -1.0),
        c(1.0, -1.0, 1.0),
        c(1.0, 1.0, 1.0),
        t,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(-1.0, -1.0, -1.0),
        c(-1.0, 1.0, -1.0),
        c(-1.0, 1.0, 1.0),
        c(-1.0, -1.0, 1.0),
        -t,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(-1.0, 1.0, 1.0),
        c(1.0, 1.0, 1.0),
        c(1.0, -1.0, 1.0),
        c(-1.0, -1.0, 1.0),
        u,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(-1.0, -1.0, -1.0),
        c(1.0, -1.0, -1.0),
        c(1.0, 1.0, -1.0),
        c(-1.0, 1.0, -1.0),
        -u,
        uv_scale,
    );
}

/// Emits one curved "billowing sail" tower matching Moshe Safdie's Raffles City Chongqing:
/// tapered leaning prism tiers with vertical edge fins and 2 dark mechanical refuge bands.
#[allow(clippy::too_many_arguments)]
fn rc_push_curved_tower(
    glass_ribbon: &mut CpuMesh,
    glass_blue: &mut CpuMesh,
    fin_mesh: &mut CpuMesh,
    dark_band: &mut CpuMesh,
    base_xz: Vec2,
    t_xz: Vec2,
    n_river_xz: Vec2,
    base_y: f32,
    height_m: f32,
    half_t: f32,
    half_n: f32,
    lean_river_m: f32,
    use_blue_glass: bool,
) {
    let tiers = 10usize;
    let t3 = Vec3::new(t_xz.x, 0.0, t_xz.y);
    let n3 = Vec3::new(n_river_xz.x, 0.0, n_river_xz.y);
    let up = Vec3::Y;

    // Gentle billowing sail curve leaning toward the river confluence.
    let profile_at = |frac: f32| -> (f32, f32, f32) {
        let curve = (frac * std::f32::consts::PI * 0.65).sin() * lean_river_m;
        let taper = 1.0 - 0.14 * frac * frac;
        (curve, half_t * taper, half_n * taper)
    };

    for k in 0..tiers {
        let f0 = k as f32 / tiers as f32;
        let f1 = (k + 1) as f32 / tiers as f32;
        let y0 = base_y + f0 * height_m;
        let y1 = base_y + f1 * height_m;
        let (c0, ht0, hn0) = profile_at(f0);
        let (c1, ht1, hn1) = profile_at(f1);
        let is_mech = k == 3 || k == 6;

        let p0 = |st: f32, sn: f32| {
            Vec3::new(base_xz.x, y0, base_xz.y) + t3 * (st * ht0) + n3 * (c0 + sn * hn0)
        };
        let p1 = |st: f32, sn: f32| {
            Vec3::new(base_xz.x, y1, base_xz.y) + t3 * (st * ht1) + n3 * (c1 + sn * hn1)
        };
        let target: &mut CpuMesh = if is_mech {
            dark_band
        } else if use_blue_glass {
            glass_blue
        } else {
            glass_ribbon
        };

        rc_push_quad(
            target,
            p0(-1.0, 1.0),
            p0(1.0, 1.0),
            p1(1.0, 1.0),
            p1(-1.0, 1.0),
            n3,
            16.0,
        );
        rc_push_quad(
            target,
            p0(1.0, -1.0),
            p0(-1.0, -1.0),
            p1(-1.0, -1.0),
            p1(1.0, -1.0),
            -n3,
            16.0,
        );
        rc_push_quad(
            target,
            p0(1.0, 1.0),
            p0(1.0, -1.0),
            p1(1.0, -1.0),
            p1(1.0, 1.0),
            t3,
            16.0,
        );
        rc_push_quad(
            target,
            p0(-1.0, -1.0),
            p0(-1.0, 1.0),
            p1(-1.0, 1.0),
            p1(-1.0, -1.0),
            -t3,
            16.0,
        );

        // Vertical silver/champagne edge sail fins on all 4 corners + spandrel ring
        let mid_y = (y0 + y1) * 0.5;
        let mid_c = (c0 + c1) * 0.5;
        let mid_ht = (ht0 + ht1) * 0.5;
        let mid_hn = (hn0 + hn1) * 0.5;
        let seg_h = (y1 - y0) * 0.5;
        let fin_center = Vec3::new(base_xz.x, mid_y, base_xz.y) + n3 * mid_c;
        for st in [-1.0f32, 1.0] {
            for sn in [-1.0f32, 1.0] {
                rc_push_box(
                    fin_mesh,
                    fin_center + t3 * (st * (mid_ht + 0.35)) + n3 * (sn * (mid_hn + 0.35)),
                    t3,
                    n3,
                    up,
                    0.85,
                    0.85,
                    seg_h + 0.15,
                    8.0,
                );
            }
        }
        rc_push_box(
            fin_mesh,
            Vec3::new(base_xz.x, y1, base_xz.y) + n3 * c1,
            t3,
            n3,
            up,
            ht1 + 0.45,
            hn1 + 0.45,
            0.55,
            10.0,
        );
    }

    let (ct, htt, hnt) = profile_at(1.0);
    let top = Vec3::new(base_xz.x, base_y + height_m, base_xz.y) + n3 * ct;
    let tc = |st: f32, sn: f32| top + t3 * (st * htt) + n3 * (sn * hnt);
    rc_push_quad(
        fin_mesh,
        tc(-1.0, 1.0),
        tc(1.0, 1.0),
        tc(1.0, -1.0),
        tc(-1.0, -1.0),
        up,
        12.0,
    );
}

/// Builds the iconic 8-tower **Raffles City Chongqing** (`来福士广场`) complex at
/// the tip of the Yuzhong peninsula:
/// - 4 main curved sail towers (250 m) supporting the 300 m horizontal "Crystal" skybridge
/// - 2 taller curved sail towers (354.5 m) standing in front facing the river confluence
/// - 2 shorter flanking towers (235 m) stepping behind/outward
/// - 300 m arched cylindrical glass-and-ribbed-steel "Crystal" skybridge with cantilevered prows
/// - 3-tier stepped limestone retail podium skirted deep into the peninsula slope
pub(super) fn append_raffles_city(families: &mut [CpuMesh], podium: &mut CpuMesh) {
    let origin = Vec2::new(1276.0, -196.0);
    let t_xz = Vec2::new(0.992, -0.128).normalize();
    let n_river_xz = Vec2::new(-0.128, -0.992).normalize();
    let t3 = Vec3::new(t_xz.x, 0.0, t_xz.y);
    let n3 = Vec3::new(n_river_xz.x, 0.0, n_river_xz.y);
    let up = Vec3::Y;
    let base_y = 36.0f32;

    let empty = || CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ribbon_mesh = std::mem::replace(&mut families[1], empty());
    let mut blue_mesh = std::mem::replace(&mut families[0], empty());
    let mut dark_mesh = std::mem::replace(&mut families[2], empty());
    let mut fin_mesh = std::mem::replace(&mut families[4], empty());
    let mut teal_mesh = std::mem::replace(&mut families[8], empty());

    // 1. Three-tier stepped limestone retail podium (skirted to y = 14 m for slopes)
    let podium_tiers: [(f32, f32, f32, f32, f32); 3] = [
        (10.0, 168.0, 44.0, 14.0, base_y + 7.5),
        (14.0, 152.0, 36.0, base_y + 7.2, base_y + 13.5),
        (18.0, 132.0, 28.0, base_y + 13.2, base_y + 19.0),
    ];
    for (n_off, ht, hn, y0, y1) in podium_tiers {
        let cy = (y0 + y1) * 0.5;
        let p_center = Vec3::new(origin.x, cy, origin.y) + n3 * n_off;
        rc_push_box(podium, p_center, t3, n3, up, ht, hn, (y1 - y0) * 0.5, 14.0);
    }

    // 2. Four main curved sail towers (250 m) supporting the 300 m "Crystal" skybridge
    let main_towers: [(f32, f32, f32, f32); 4] = [
        (-114.0, -4.0, 15.5, 25.0),
        (-38.0, 10.0, 15.5, 25.0),
        (38.0, 10.0, 15.5, 25.0),
        (114.0, -4.0, 15.5, 25.0),
    ];
    for (s_off, n_off, ht, hn) in main_towers {
        let pos = origin + t_xz * s_off + n_river_xz * n_off;
        rc_push_curved_tower(
            &mut ribbon_mesh,
            &mut blue_mesh,
            &mut fin_mesh,
            &mut dark_mesh,
            pos,
            t_xz,
            n_river_xz,
            base_y,
            250.0,
            ht,
            hn,
            10.5,
            false,
        );
    }

    // 3. Two taller iconic sail towers (354.5 m) standing IN FRONT facing the river confluence
    for s_off in [-38.0f32, 38.0] {
        let pos = origin + t_xz * s_off + n_river_xz * 62.0;
        rc_push_curved_tower(
            &mut ribbon_mesh,
            &mut blue_mesh,
            &mut fin_mesh,
            &mut dark_mesh,
            pos,
            t_xz,
            n_river_xz,
            base_y,
            354.5,
            17.0,
            27.5,
            12.0,
            true,
        );
    }

    // 4. Two shorter flanking towers (235 m) stepping behind/outward (Photo 2)
    for s_off in [-156.0f32, 156.0] {
        let pos = origin + t_xz * s_off - n_river_xz * 30.0;
        rc_push_curved_tower(
            &mut ribbon_mesh,
            &mut blue_mesh,
            &mut fin_mesh,
            &mut dark_mesh,
            pos,
            t_xz,
            n_river_xz,
            base_y,
            235.0,
            14.5,
            22.0,
            8.0,
            false,
        );
    }

    // 5. The 300 m horizontal curved cylindrical "Crystal" skybridge across T1-T4
    let crystal_half_len = 150.0f32;
    let crystal_y = base_y + 250.0 + 9.5;
    let segs = 24usize;
    let sides = 10usize;
    let rx = 13.5f32;
    let ry = 11.8f32;
    let ring_center = |s: f32| -> Vec3 {
        let frac = s / crystal_half_len;
        let bow = (1.0 - frac * frac) * 14.0;
        Vec3::new(origin.x, crystal_y, origin.y) + t3 * s + n3 * (bow + 6.0)
    };

    for i in 0..segs {
        let s0 = -crystal_half_len + (i as f32 / segs as f32) * (crystal_half_len * 2.0);
        let s1 = -crystal_half_len + ((i + 1) as f32 / segs as f32) * (crystal_half_len * 2.0);
        let c0 = ring_center(s0);
        let c1 = ring_center(s1);
        for j in 0..sides {
            let a0 = (j as f32 / sides as f32) * std::f32::consts::TAU;
            let a1 = ((j + 1) as f32 / sides as f32) * std::f32::consts::TAU;
            let off0 = n3 * (a0.cos() * rx) + up * (a0.sin() * ry);
            let off1 = n3 * (a1.cos() * rx) + up * (a1.sin() * ry);
            let amid = (a0 + a1) * 0.5;
            let out_dir = (n3 * amid.cos() + up * amid.sin()).normalize_or_zero();
            rc_push_quad(
                &mut teal_mesh,
                c0 + off0,
                c1 + off0,
                c1 + off1,
                c0 + off1,
                out_dir,
                8.0,
            );
        }
        // Circumferential silver-steel structural ring rib between glass bays
        let rib_w = 0.72f32;
        for j in 0..sides {
            let a0 = (j as f32 / sides as f32) * std::f32::consts::TAU;
            let a1 = ((j + 1) as f32 / sides as f32) * std::f32::consts::TAU;
            let off0 = n3 * (a0.cos() * (rx + 0.85)) + up * (a0.sin() * (ry + 0.85));
            let off1 = n3 * (a1.cos() * (rx + 0.85)) + up * (a1.sin() * (ry + 0.85));
            let amid = (a0 + a1) * 0.5;
            let out_dir = (n3 * amid.cos() + up * amid.sin()).normalize_or_zero();
            rc_push_quad(
                &mut fin_mesh,
                c0 - t3 * rib_w + off0,
                c0 + t3 * rib_w + off0,
                c0 + t3 * rib_w + off1,
                c0 - t3 * rib_w + off1,
                out_dir,
                6.0,
            );
        }
    }
    // End observation deck bulkheads closing both cantilevered Crystal prows
    for end_s in [-crystal_half_len, crystal_half_len] {
        let ec = ring_center(end_s);
        rc_push_box(
            &mut fin_mesh,
            ec,
            t3,
            n3,
            up,
            1.4,
            rx * 0.88,
            ry * 0.82,
            8.0,
        );
    }

    families[1] = ribbon_mesh;
    families[0] = blue_mesh;
    families[2] = dark_mesh;
    families[4] = fin_mesh;
    families[8] = teal_mesh;
}
