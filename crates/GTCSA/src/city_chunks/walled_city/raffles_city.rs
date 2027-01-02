//! Raffles City Chongqing (`来福士广场`) custom 8-tower sail landmark & 300 m
//! "Crystal" skybridge emitted into walled-city chunk `(9, -2)`.

use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

/// Wave-0 ground texture set the Raffles City forecourt / plaza apron is
/// authored for (`tools/fixtures/ground_textures.json#granite_slabs`).
pub(super) const RAFFLES_PLAZA_GROUND_SET: &str = "granite_slabs";
/// Physical tile repeat of [`RAFFLES_PLAZA_GROUND_SET`], metres.
pub(super) const RAFFLES_PLAZA_TILE_M: f32 = 2.4;
/// Width of the granite plaza apron around the retail podium, metres.
pub(super) const RAFFLES_PLAZA_APRON_M: f32 = 14.0;
/// Width kept on the podium's inner (landward) side, narrower than the river
/// apron so the slab does not push toward the Chaotianmen subway entrance.
const RAFFLES_PLAZA_NORTH_APRON_M: f32 = 4.0;
/// Depth the plaza's outer skirt reaches below the terrace to meet the slope.
const RAFFLES_PLAZA_SKIRT_M: f32 = 1.5;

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

/// Emits an upward-facing plaza/ground quad on the Wave-0 ground stack.
///
/// UVs are world metres divided by [`RAFFLES_PLAZA_TILE_M`] (the bound set's
/// `tile_metres`), matching the P0D world-space top-down ground projection;
/// the face is always wound upward and carries a +Y normal and a tangent along
/// world +X.
fn rc_push_plaza_quad(mesh: &mut CpuMesh, a: Vec3, mut b: Vec3, c: Vec3, mut d: Vec3) {
    let mut n = (b - a).cross(c - a).normalize_or_zero();
    if n.y < 0.0 {
        std::mem::swap(&mut b, &mut d);
        n = -n;
    }
    let base = mesh.verts.len() as u32;
    for p in [a, b, c, d] {
        mesh.verts.push(Vertex {
            pos: p.to_array(),
            normal: n.to_array(),
            uv: [p.x / RAFFLES_PLAZA_TILE_M, p.z / RAFFLES_PLAZA_TILE_M],
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
    }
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
    crown_glow: &mut CpuMesh,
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
    // v0.3.1 WS-P2C: crown detail — a silver crown collar wrapping the top
    // tier, a glazed crown lighting band just below it, and the stepped roof
    // parapet box capped flush at the roof line.
    rc_push_box(
        fin_mesh,
        top - up * 1.5,
        t3,
        n3,
        up,
        htt + 0.62,
        hnt + 0.62,
        0.85,
        8.0,
    );
    rc_push_box(
        crown_glow,
        top - up * 2.65,
        t3,
        n3,
        up,
        htt + 0.52,
        hnt + 0.52,
        0.42,
        8.0,
    );
    rc_push_box(
        fin_mesh,
        top - up * 0.45,
        t3,
        n3,
        up,
        htt * 0.88,
        hnt * 0.88,
        0.42,
        8.0,
    );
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

    // 1b. Granite forecourt / plaza apron wrapping the podium at its base
    // terrace (y = base_y).  UVs are in the Wave-0 `granite_slabs` 2.4 m tile,
    // the outer edge drops a skirt into the slope so the slab never floats,
    // and the north apron stays 4 m wide to keep the Chaotianmen subway
    // entrance stair well (z > -155 m) clear.
    let (inner_ht, inner_hn, inner_n) = (podium_tiers[0].1, podium_tiers[0].2, podium_tiers[0].0);
    let outer_ht = inner_ht + RAFFLES_PLAZA_APRON_M;
    let outer_n_max = inner_n + inner_hn + RAFFLES_PLAZA_APRON_M;
    let outer_n_min = inner_n - inner_hn - RAFFLES_PLAZA_NORTH_APRON_M;
    let inner_n_min = inner_n - inner_hn;
    let inner_n_max = inner_n + inner_hn;
    let plaza_point = |s: f32, n: f32| -> Vec3 {
        let xz = origin + t_xz * s + n_river_xz * n;
        let y = base_y.max(super::terrain_y(xz.x, xz.y) + 0.06);
        Vec3::new(xz.x, y, xz.y)
    };
    let plaza_quad = |podium: &mut CpuMesh, corners: [(f32, f32); 4]| {
        let [a, b, c, d] = corners.map(|(s, n)| plaza_point(s, n));
        rc_push_plaza_quad(podium, a, b, c, d);
    };
    // East and west aprons span the full n range; the river apron closes the
    // south side and the narrow north apron sits between the subway and the
    // podium.
    plaza_quad(
        podium,
        [
            (inner_ht, outer_n_min),
            (outer_ht, outer_n_min),
            (outer_ht, outer_n_max),
            (inner_ht, outer_n_max),
        ],
    );
    plaza_quad(
        podium,
        [
            (-outer_ht, outer_n_min),
            (-inner_ht, outer_n_min),
            (-inner_ht, outer_n_max),
            (-outer_ht, outer_n_max),
        ],
    );
    plaza_quad(
        podium,
        [
            (-inner_ht, inner_n_max),
            (inner_ht, inner_n_max),
            (inner_ht, outer_n_max),
            (-inner_ht, outer_n_max),
        ],
    );
    plaza_quad(
        podium,
        [
            (-inner_ht, outer_n_min),
            (inner_ht, outer_n_min),
            (inner_ht, inner_n_min),
            (-inner_ht, inner_n_min),
        ],
    );
    // Outer skirt: four vertical stone faces from the plaza edge down into the
    // slope, so the terrace reads as built retaining work rather than a slab.
    let skirt = |podium: &mut CpuMesh, a: (f32, f32), b: (f32, f32), outward: Vec3| {
        let top_a = plaza_point(a.0, a.1);
        let top_b = plaza_point(b.0, b.1);
        let bottom =
            |p: Vec3| Vec3::new(p.x, super::terrain_y(p.x, p.z) - RAFFLES_PLAZA_SKIRT_M, p.z);
        rc_push_quad(
            podium,
            top_a,
            top_b,
            bottom(top_b),
            bottom(top_a),
            outward,
            RAFFLES_PLAZA_TILE_M,
        );
    };
    skirt(podium, (outer_ht, outer_n_min), (outer_ht, outer_n_max), t3);
    skirt(
        podium,
        (-outer_ht, outer_n_max),
        (-outer_ht, outer_n_min),
        -t3,
    );
    skirt(
        podium,
        (outer_ht, outer_n_max),
        (-outer_ht, outer_n_max),
        n3,
    );
    skirt(
        podium,
        (-outer_ht, outer_n_min),
        (outer_ht, outer_n_min),
        -n3,
    );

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
            &mut teal_mesh,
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
            &mut teal_mesh,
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
            &mut teal_mesh,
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
        // v0.3.1 WS-P2C: longitudinal silver truss ribs running the full 300 m
        // length at 8 radial stations, tying the ring ribs into a real tube
        // silhouette instead of bare glass hoops.
        let c_mid = (c0 + c1) * 0.5;
        for ri in 0..8 {
            let a = ri as f32 * std::f32::consts::TAU / 8.0;
            let radial = (n3 * a.cos() + up * a.sin()).normalize_or_zero();
            let binormal = t3.cross(radial).normalize_or_zero();
            let off = n3 * (a.cos() * (rx + 0.90)) + up * (a.sin() * (ry + 0.90));
            rc_push_box(
                &mut fin_mesh,
                c_mid + off,
                t3,
                radial,
                binormal,
                (s1 - s0) * 0.5 + 0.06,
                0.15,
                0.28,
                6.0,
            );
        }
    }
    // v0.3.1 WS-P2C: structural connection collars where the Crystal passes
    // through the four main sail towers.
    for s_off in [-114.0f32, -38.0, 38.0, 114.0] {
        rc_push_box(
            &mut fin_mesh,
            ring_center(s_off),
            t3,
            n3,
            up,
            1.9,
            rx + 1.35,
            ry + 1.15,
            8.0,
        );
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
