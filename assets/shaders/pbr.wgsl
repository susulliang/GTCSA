struct ProbeSh {
    c0: vec4<f32>, // L0 RGB + pad
    cx: vec4<f32>, // L1_x RGB + pad
    cy: vec4<f32>, // L1_y RGB + pad
    cz: vec4<f32>, // L1_z RGB + pad
};

@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var<storage, read> u_lights: array<LocalLight>;
@group(0) @binding(2) var<storage, read> u_probes: array<ProbeSh>;
@group(0) @binding(3) var t_csm: texture_depth_2d_array;
@group(0) @binding(4) var s_csm: sampler_comparison;
@group(0) @binding(5) var t_roof_height: texture_2d<f32>;
@group(0) @binding(6) var s_linear: sampler;

@group(1) @binding(0) var t_albedo: texture_2d<f32>;
@group(1) @binding(1) var t_normal: texture_2d<f32>;
@group(1) @binding(2) var t_arm: texture_2d<f32>; // R=AO, G=Roughness, B=Metallic
// Optional packed surface mask (workstream I): R = gutter/basin, G = cover/shelter,
// B = sign-letter emission, A = presence (>=0.5). The neutral fallback texel is
// (1, 0, 1, 0), so a material without the file keeps the legacy wetness and
// emission behaviour exactly.
@group(1) @binding(3) var t_surface_mask: texture_2d<f32>;

// Per-instance transforms live in a growable storage buffer and are indexed by
// `@builtin(instance_index)`, which replaces the old fixed 4,096-slot uniform ring.
struct InstanceData {
    model: mat4x4<f32>,
    tint_snow: vec4<f32>, // rgb = tint, w = snow weight / view-mode flags
};

@group(2) @binding(0) var<storage, read> u_instances: array<InstanceData>;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
    @builtin(instance_index) instance_index: u32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_n: vec3<f32>,
    @location(2) world_t: vec3<f32>,
    @location(3) world_b: vec3<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) view_z: f32,
    @location(6) tint_snow: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let inst = u_instances[in.instance_index];
    let wp0 = (inst.model * vec4<f32>(in.pos, 1.0)).xyz;
    // v0.3.1 foliage wind: zero for non-foliage instances (fol_weight = 0).
    let wp = wp0 + fol_wind_offset(wp0, u_frame.cam_pos.w, fol_weight(inst.tint_snow));
    let n_mat = mat3x3<f32>(
        inst.model[0].xyz,
        inst.model[1].xyz,
        inst.model[2].xyz,
    );
    let wn = normalize(n_mat * in.normal);
    let wt = normalize(n_mat * in.tangent.xyz);
    let wb = cross(wn, wt) * in.tangent.w;
    let vp = u_frame.view * vec4<f32>(wp, 1.0);

    var out: VsOut;
    out.clip_pos = u_frame.view_proj * vec4<f32>(wp, 1.0);
    out.world_pos = wp;
    out.world_n = wn;
    out.world_t = wt;
    out.world_b = wb;
    out.uv = in.uv;
    out.view_z = -vp.z;
    out.tint_snow = inst.tint_snow;
    return out;
}

const PI: f32 = 3.14159265;
/// Share of the far mist mix reached at the end of the mid distance band.
const MIST_MID_SHARE: f32 = 0.46;

fn distribution_ggx(n_dot_h: f32, rough: f32) -> f32 {
    let a = rough * rough;
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d + 0.0001);
}

fn geometry_smith(n_dot_v: f32, n_dot_l: f32, rough: f32) -> f32 {
    let r = rough + 1.0;
    let k = (r * r) / 8.0;
    let g1 = n_dot_v / (n_dot_v * (1.0 - k) + k + 0.0001);
    let g2 = n_dot_l / (n_dot_l * (1.0 - k) + k + 0.0001);
    return g1 * g2;
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

/// Smooth 2D value noise (4 hash taps). Used for procedural grime, rust drips and
/// rain streaks entirely in world space, so no additional texture or UV channel is
/// needed and batched/rotated geometry cannot stretch the pattern.
fn vnoise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

/// Quality-driven PCF lookup for one cascade. The active preset selects 1 hard
/// tap, a 4-tap rotated box or a 9-tap soft ring; the rotation is derived from
/// the world position (not screen space) so the penumbra pattern is stable.
fn sample_cascade(cascade: u32, world_pos: vec3<f32>, bias: f32, rot: f32) -> f32 {
    let sc = u_frame.cascade_mats[cascade] * vec4<f32>(world_pos, 1.0);
    let proj = sc.xyz / sc.w;
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, -proj.y * 0.5 + 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }
    let texel = 1.0 / f32(textureDimensions(t_csm).x);
    let taps = u32(u_frame.csm_params.y + 0.5);
    if (taps <= 1u) {
        return textureSampleCompareLevel(t_csm, s_csm, uv, i32(cascade), proj.z - bias);
    }

    let cs = cos(rot);
    let sn = sin(rot);
    let r0 = vec2<f32>(cs, sn);
    let r1 = vec2<f32>(-sn, cs);
    if (taps <= 4u) {
        var acc4 = 0.0;
        for (var i = 0u; i < 4u; i++) {
            let sx = select(-0.5, 0.5, (i & 1u) == 1u);
            let sy = select(-0.5, 0.5, (i & 2u) == 2u);
            let off = vec2<f32>(sx * r0.x + sy * r1.x, sx * r0.y + sy * r1.y) * texel * 1.35;
            acc4 += textureSampleCompareLevel(t_csm, s_csm, uv + off, i32(cascade), proj.z - bias);
        }
        return acc4 * 0.25;
    }

    let spread = mix(1.55, 2.35, clamp(u_frame.csm_params.z, 0.0, 1.0));
    var acc = textureSampleCompareLevel(t_csm, s_csm, uv, i32(cascade), proj.z - bias);
    // 8 directions on a ring -> soft 2-texel penumbra without visible box stepping
    for (var i = 0u; i < 8u; i++) {
        let ang = f32(i) * 0.785398163;
        let dir = vec2<f32>(cos(ang), sin(ang));
        let off = vec2<f32>(dot(dir, r0), dot(dir, r1)) * texel * spread;
        acc += textureSampleCompareLevel(t_csm, s_csm, uv + off, i32(cascade), proj.z - bias);
    }
    return acc / 9.0;
}

fn sample_csm(world_pos: vec3<f32>, view_z: f32, n_dot_l: f32) -> f32 {
    let n_cascades = u32(u_frame.csm_params.x + 0.5);
    var cascade = n_cascades - 1u;
    if (view_z < u_frame.cascade_splits.x) {
        cascade = 0u;
    } else if (n_cascades > 2u && view_z < u_frame.cascade_splits.y) {
        cascade = 1u;
    } else if (n_cascades > 3u && view_z < u_frame.cascade_splits.z) {
        cascade = 2u;
    }
    let bias_base = max(0.0006 * (1.0 - n_dot_l), 0.0002);
    let rot = hash21(floor(world_pos.xz * 24.0)) * 6.283185307;
    let bias = bias_base * (1.0 + f32(cascade) * 0.6);
    var vis = sample_cascade(cascade, world_pos, bias, rot);

    // Cross-fade into the next cascade over the last 14% of its range: kills the hard
    // shadow-resolution seam that a plain split-distance switch produces.
    var split = 1.0e9;
    if (cascade == 0u) {
        split = u_frame.cascade_splits.x;
    } else if (cascade == 1u) {
        split = u_frame.cascade_splits.y;
    } else if (cascade == 2u) {
        split = u_frame.cascade_splits.z;
    }
    let fade_start = split * 0.86;
    if (cascade + 1u < n_cascades && view_z > fade_start) {
        let t = clamp((view_z - fade_start) / max(split - fade_start, 0.001), 0.0, 1.0);
        let next = cascade + 1u;
        let vis_next = sample_cascade(next, world_pos, bias_base * (1.0 + f32(next) * 0.6), rot);
        vis = mix(vis, vis_next, t);
    }
    return vis;
}

fn eval_probe(idx: u32, n: vec3<f32>) -> vec3<f32> {
    let p = u_probes[idx];
    let irr = p.c0.xyz + p.cx.xyz * n.x + p.cy.xyz * n.y + p.cz.xyz * n.z;
    return clamp(irr, vec3<f32>(0.02), vec3<f32>(1.35));
}

fn sample_gi_probes(world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let dims = u_frame.probe_grid_dims.xyz;
    let cell = u_frame.probe_grid_min.w;
    let rel = (world_pos - u_frame.probe_grid_min.xyz) / cell;
    let p0 = vec3<u32>(clamp(vec3<i32>(floor(rel)), vec3<i32>(0), vec3<i32>(dims) - 2));
    let f = clamp(rel - vec3<f32>(p0), vec3<f32>(0.0), vec3<f32>(1.0));

    var accum = vec3<f32>(0.0);
    for (var dz = 0u; dz < 2u; dz++) {
        let wz = select(1.0 - f.z, f.z, dz == 1u);
        for (var dy = 0u; dy < 2u; dy++) {
            let wy = select(1.0 - f.y, f.y, dy == 1u);
            for (var dx = 0u; dx < 2u; dx++) {
                let wx = select(1.0 - f.x, f.x, dx == 1u);
                let c = p0 + vec3<u32>(dx, dy, dz);
                let idx = (c.z * dims.y + c.y) * dims.x + c.x;
                accum += eval_probe(idx, n) * (wx * wy * wz);
            }
        }
    }
    return accum;
}

/// Baked local street/sky environment (workstream I). The card is projected to an
/// L0 + L1 spherical harmonic on the CPU, so a region's baked street colour costs
/// three multiplies instead of a cubemap fetch and is exactly the face colour on
/// each axis. `debug_params.z` is 0 when no card is assigned, which keeps the old
/// analytic sky approximation as the fallback.
fn eval_street_env(dir: vec3<f32>) -> vec3<f32> {
    let sh = u_frame.street_env_sh;
    let c = sh[0].xyz + sh[1].xyz * dir.x + sh[2].xyz * dir.y + sh[3].xyz * dir.z;
    return max(c, vec3<f32>(0.0));
}

/// v0.2.20 (W1) architectural skyline reflection environment.
/// A 2nd-order SH cannot encode adjacent tower silhouettes, sky gaps or mullion
/// lines, which left glass reading as a smooth grey gradient. This analytic
/// cityscape returns bright sky sectors broken by angular tower masses with
/// window grids and sun glints, plus warm ground bounce below the horizon.
fn eval_skyline_reflection(dir: vec3<f32>) -> vec3<f32> {
    let d = normalize(dir);
    let sky_t = clamp(d.y * 1.35, 0.0, 1.0);
    var env = mix(u_frame.sky_horizon.rgb * 1.14, u_frame.sky_zenith.rgb * 1.08, pow(sky_t, 0.62));

    let sun = normalize(u_frame.sun_dir.xyz);
    let sun_dot = max(dot(d, sun), 0.0);
    let sun_spec = pow(sun_dot, 240.0) * 5.0 + pow(sun_dot, 20.0) * 0.32;
    env += u_frame.sun_color.rgb * sun_spec * clamp(u_frame.sun_dir.w, 0.0, 3.0);

    if (d.y > -0.18) {
        let tau = 6.2831853;
        let az = atan2(d.z, d.x);
        let sector_f = (az + PI) / tau * 28.0;
        let s_id = floor(sector_f);
        let s_frac = fract(sector_f);
        let h1 = hash21(vec2<f32>(s_id, 7.3));
        let h2 = hash21(vec2<f32>(s_id * 1.7 + 3.1, 19.1));
        let occupied = step(0.30, h2);
        let top_slope = 0.12 + h1 * 0.78;
        let horiz = max(length(d.xz), 0.05);
        let slope = d.y / horiz;
        if (slope < top_slope && slope > -0.05 && s_frac > 0.055 && s_frac < 0.945 && occupied > 0.5) {
            let cols = 6.0 + floor(h1 * 6.0);
            let col = fract(s_frac * cols);
            let floor_idx = floor((slope + 0.05) * 44.0);
            let row = fract((slope + 0.05) * 44.0);
            let mullion = select(1.0, 0.42, col < 0.09 || row < 0.13);
            let win_rnd = hash21(vec2<f32>(s_id * 31.0 + floor(s_frac * cols), floor_idx));
            let glass_base = mix(vec3<f32>(0.055, 0.088, 0.112), vec3<f32>(0.14, 0.108, 0.072), step(0.64, h2));
            let lit_room = step(0.84, win_rnd) * vec3<f32>(0.17, 0.13, 0.065);
            let sky_edge = smoothstep(top_slope - 0.06, top_slope, slope) * u_frame.sky_horizon.rgb * 0.22;
            env = glass_base * mullion + lit_room + sky_edge;
        }
    }

    if (d.y < 0.0) {
        let ground_b = u_frame.sky_horizon.rgb * 0.34 + u_frame.sun_color.rgb * 0.10 * clamp(u_frame.sun_dir.w, 0.0, 2.0);
        env = mix(env, ground_b, smoothstep(0.0, -0.12, d.y));
    }
    return env;
}

/// Three-band atmospheric mist: a clear near band, a mid band that only reduces
/// contrast and a far band that reaches the maximum mix. The band edges and the
/// maximum are uniforms owned by `AtmosphereSettings` in Rust, so the cheap CPU
/// tests cover the ordering instead of duplicating the curve in the shader.
fn mist_weight(view_z: f32) -> f32 {
    let b1 = max(u_frame.atmosphere.x, 0.0);
    let b2 = max(u_frame.atmosphere.y, b1 + 0.001);
    let b3 = max(u_frame.atmosphere.z, b2 + 0.001);
    let far_mix = clamp(u_frame.atmosphere.w, 0.0, 1.0);
    let mid_mix = far_mix * MIST_MID_SHARE;
    let t_mid = smoothstep(b1, b2, view_z);
    let t_far = smoothstep(b2, b3, view_z);
    return mix(mix(0.0, mid_mix, t_mid), far_mix, t_far);
}

fn dist_point_seg_sq(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>) -> f32 {
    let ab = b - a;
    let l2 = max(dot(ab, ab), 1e-6);
    let t = clamp(dot(p - a, ab) / l2, 0.0, 1.0);
    let d = p - (a + ab * t);
    return dot(d, d);
}

fn ray_capsule_dist(ro: vec3<f32>, rd: vec3<f32>, max_t: f32, a: vec3<f32>, b: vec3<f32>) -> f32 {
    let d1 = rd * max_t;
    let d2 = b - a;
    let r = ro - a;
    let a1 = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    var s = 0.0;
    var t = 0.0;
    if (a1 <= 1e-6 && e <= 1e-6) {
        return length(ro - a);
    }
    if (a1 <= 1e-6) {
        t = clamp(f / e, 0.0, 1.0);
    } else {
        let c = dot(d1, r);
        if (e <= 1e-6) {
            s = clamp(-c / a1, 0.0, 1.0);
        } else {
            let b1 = dot(d1, d2);
            let denom = a1 * e - b1 * b1;
            if (denom > 1e-6) {
                s = clamp((b1 * f - c * e) / denom, 0.0, 1.0);
            }
            t = (b1 * s + f) / e;
            if (t < 0.0) {
                t = 0.0;
                s = clamp(-c / a1, 0.0, 1.0);
            } else if (t > 1.0) {
                t = 1.0;
                s = clamp((b1 - c) / a1, 0.0, 1.0);
            }
        }
    }
    let c1 = ro + d1 * s;
    let c2 = a + d2 * t;
    return length(c1 - c2);
}

fn pom_height(uv: vec2<f32>, use_arm: bool) -> f32 {
    if (use_arm) {
        return clamp(textureSampleLevel(t_arm, s_linear, uv, 0.0).a, 0.0, 1.0);
    }
    let c = textureSampleLevel(t_albedo, s_linear, uv, 0.0).rgb;
    return clamp(dot(c, vec3<f32>(0.299, 0.587, 0.114)), 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let face_sign = select(-1.0, 1.0, front_facing);
    let n_n = normalize(in.world_n) * face_sign;
    var t_n = normalize(in.world_t);
    var b_n = normalize(in.world_b);
    let v = normalize(u_frame.cam_pos.xyz - in.world_pos);

    // v0.3.1 ground stack: materials loaded from `assets/textures/ground/` are
    // projected top-down in world space (`uv = world_xz / tile_metres`) with a
    // stochastic per-cell rotation/flip/offset (`gd_tile`). The tangent frame is
    // rotated by the same per-cell transform so normal-map bevels stay aligned
    // with the sun. Non-ground materials keep their mesh UVs and tangent frame
    // byte-for-byte; `is_ground` comes from the per-material uniform so this
    // branch is uniform per draw.
    let is_ground = u_ground.params.x > 0.5;
    let g_tile = max(u_ground.params.y, 0.05);
    var surf_uv = in.uv;
    if (is_ground) {
        let gt0 = gd_tile(in.world_pos.xz, g_tile);
        t_n = gd_world_tangent(gt0.tangent_xz, n_n);
        b_n = gd_world_tangent(gt0.bitangent_xz, n_n);
        surf_uv = gt0.uv;
    }
    let uv_dx = dpdx(surf_uv);
    let uv_dy = dpdy(surf_uv);
    let g_uv_dx = dpdx(in.world_pos.xz / g_tile);
    let g_uv_dy = dpdy(in.world_pos.xz / g_tile);

    var sample_uv = surf_uv;
    var interior_depth = 0.0;
    let is_interior = in.tint_snow.w < -0.5 && in.tint_snow.w > -1.5;
    if (is_interior) {
        let v_ts = vec3<f32>(dot(v, t_n), dot(v, b_n), max(dot(v, n_n), 0.24));
        let p_step = vec2<f32>(v_ts.x, -v_ts.y) / v_ts.z * (0.18 / 5.0);
        var cur_uv = surf_uv;
        var cur_layer = 0.0;
        for (var s = 0; s < 5; s++) {
            let h_depth = textureSampleLevel(t_arm, s_linear, clamp(cur_uv, vec2<f32>(0.01), vec2<f32>(0.99)), 0.0).a;
            if (h_depth <= cur_layer) {
                break;
            }
            cur_uv -= p_step;
            cur_layer += 0.2;
        }
        sample_uv = clamp(cur_uv, vec2<f32>(0.005), vec2<f32>(0.995));
        // Deeper parallax hits are further into the room: attenuate and cool them so the
        // glass reads as a recess instead of a flat sticker.
        interior_depth = cur_layer;
    }

    var alb_s = textureSampleGrad(t_albedo, s_linear, sample_uv, uv_dx, uv_dy);
    if (alb_s.a < 0.45) {
        discard;
    }

    // Parallax Occlusion Mapping (POM) for opaque rough stone/brick/paver
    // surfaces within 36 m. Skip signages, LEDs, glass, hero facades (rough < 0.58)
    // and packs without an authored ARM height channel so text/logos never
    // double or stack when viewed from oblique angles.
    var pom_shadow = 1.0;
    let pom_fade = 1.0 - smoothstep(14.0, 36.0, in.view_z);
    // v0.3.1 clearcoat: the reserved `tint_snow.w in [-0.5, 0)` coat range is
    // excluded from POM so lacquered car paint never runs the stone/brick
    // parallax march.
    let is_clearcoat_flag = in.tint_snow.w < 0.0 && in.tint_snow.w >= -0.5;
    if (!is_interior && !is_clearcoat_flag && alb_s.a > 0.98 && in.tint_snow.w >= -0.5 && in.tint_snow.w < 1.5 && pom_fade > 0.01) {
        let arm_0 = textureSampleLevel(t_arm, s_linear, surf_uv, 0.0);
        let is_grey_r = abs(arm_0.r - arm_0.b) < 0.04 && abs(arm_0.g - arm_0.b) < 0.04 && arm_0.b > 0.35;
        let use_arm_h = arm_0.a < 0.995 && !is_grey_r && arm_0.g >= 0.58;
        if (use_arm_h) {
            let depth_scale = 0.016 * pom_fade;
            let v_ts = vec3<f32>(dot(v, t_n), dot(v, b_n), max(dot(v, n_n), 0.55));
            let num_layers = 6.0;
            let layer_depth = 1.0 / num_layers;
            let p_delta = (v_ts.xy / v_ts.z) * (depth_scale / num_layers);

            var cur_uv = surf_uv;
            var cur_layer = 0.0;
            var cur_h = 1.0 - pom_height(cur_uv, true);
            var prev_uv = cur_uv;
            var prev_h = cur_h;

            for (var s = 0; s < 6; s++) {
                if (cur_layer >= cur_h) {
                    break;
                }
                prev_uv = cur_uv;
                prev_h = cur_h;
                cur_uv -= p_delta;
                cur_layer += layer_depth;
                cur_h = 1.0 - pom_height(cur_uv, true);
            }

            let after_d = cur_h - cur_layer;
            let before_d = prev_h - (cur_layer - layer_depth);
            let weight = clamp(after_d / max(after_d - before_d, 1e-4), 0.0, 1.0);
            sample_uv = mix(cur_uv, prev_uv, weight);
            alb_s = textureSampleGrad(t_albedo, s_linear, sample_uv, uv_dx, uv_dy);

            let l_sun_pom = normalize(u_frame.sun_dir.xyz);
            let sun_ts_z = dot(l_sun_pom, n_n);
            if (sun_ts_z > 0.08) {
                let sun_delta = (vec2<f32>(dot(l_sun_pom, t_n), dot(l_sun_pom, b_n)) / max(sun_ts_z, 0.35)) * (depth_scale * 0.35);
                let h_hit = 1.0 - pom_height(sample_uv, true);
                var occ = 0.0;
                for (var k = 1; k <= 3; k++) {
                    let f = f32(k) / 3.0;
                    let h_s = 1.0 - pom_height(sample_uv + sun_delta * f, true);
                    occ = max(occ, (h_hit - h_s - f * 0.14) * 1.2);
                }
                pom_shadow = 1.0 - clamp(occ, 0.0, 0.28) * pom_fade;
            }
        }
    }

    // v0.3.1 ground POM: ground sets ship a dedicated height map (group(1)
    // binding 6) instead of an ARM alpha channel. March in world XZ so the
    // stochastic tile bombing (`gd_tile`) is honoured at every step; 4 layers
    // plus a 2-tap sun self-shadow keeps the added cost well inside the ground
    // stack budget while joints and bevels read with real depth up close.
    if (is_ground && alb_s.a > 0.98 && pom_fade > 0.01) {
        let depth_scale = 0.014 * pom_fade;
        let v_ts_g = vec3<f32>(dot(v, t_n), dot(v, b_n), max(dot(v, n_n), 0.55));
        let num_layers_g = 4.0;
        let layer_depth_g = 1.0 / num_layers_g;
        let delta_uv_g = (v_ts_g.xy / v_ts_g.z) * (depth_scale / num_layers_g);
        let delta_w = delta_uv_g * g_tile;

        var cur_w = in.world_pos.xz;
        var cur_layer = 0.0;
        var cur_h = 1.0 - gd_tile_height(cur_w, g_tile, s_linear);
        var prev_w = cur_w;
        var prev_h = cur_h;
        for (var s = 0; s < 4; s++) {
            if (cur_layer >= cur_h) {
                break;
            }
            prev_w = cur_w;
            prev_h = cur_h;
            cur_w -= delta_w;
            cur_layer += layer_depth_g;
            cur_h = 1.0 - gd_tile_height(cur_w, g_tile, s_linear);
        }
        let after_d = cur_h - cur_layer;
        let before_d = prev_h - (cur_layer - layer_depth_g);
        let weight = clamp(after_d / max(after_d - before_d, 1e-4), 0.0, 1.0);
        let hit_w = mix(cur_w, prev_w, weight);
        let gt_hit = gd_tile(hit_w, g_tile);
        surf_uv = gt_hit.uv;
        sample_uv = surf_uv;
        alb_s = textureSampleGrad(t_albedo, s_linear, sample_uv, uv_dx, uv_dy);

        let l_sun_pom_g = normalize(u_frame.sun_dir.xyz);
        let sun_ts_z_g = dot(l_sun_pom_g, n_n);
        if (sun_ts_z_g > 0.08) {
            let sun_delta_g = (vec2<f32>(dot(l_sun_pom_g, t_n), dot(l_sun_pom_g, b_n))
                / max(sun_ts_z_g, 0.35)) * (depth_scale * 0.4);
            let h_hit = 1.0 - gd_tile_height(hit_w, g_tile, s_linear);
            var occ_g = 0.0;
            for (var k = 1; k <= 2; k++) {
                let f = f32(k) / 2.0;
                let h_s = 1.0 - gd_tile_height(hit_w + sun_delta_g * f * g_tile, g_tile, s_linear);
                occ_g = max(occ_g, (h_hit - h_s - f * 0.14) * 1.2);
            }
            pom_shadow = 1.0 - clamp(occ_g, 0.0, 0.24) * pom_fade;
        }
    }

    let n_ts = textureSampleGrad(t_normal, s_linear, sample_uv, uv_dx, uv_dy).xyz * 2.0 - 1.0;
    let arm = textureSampleGrad(t_arm, s_linear, sample_uv, uv_dx, uv_dy);
    let mask_s = textureSampleGrad(t_surface_mask, s_linear, sample_uv, uv_dx, uv_dy);
    let has_mask = mask_s.a > 0.5;
    let basin = clamp(mask_s.r, 0.0, 1.0);
    let cover_mask = clamp(mask_s.g, 0.0, 1.0);
    let emission_mask = clamp(mask_s.b, 0.0, 1.0);

    let tbn = mat3x3<f32>(t_n, b_n, n_n);
    var n = normalize(tbn * n_ts);
    // v0.2.8 cream facade flag: the Chongqing massing draws with a look flag in
    // `tint_snow.w == 2.0` and its building-type tone in `tint_snow.rgb`. The
    // flag is stripped from the snow weight below, so weather and atmosphere
    // are unchanged for every other surface.
    let cream = select(0.0, 1.0, in.tint_snow.w >= 1.5 && fol_weight(in.tint_snow) < 0.5);
    // Softened normals: a cream plaster wall keeps the pack's window relief at
    // low amplitude instead of a hard normal-mapped bevel.
    n = normalize(mix(n, n_n, cream * 0.35));
    // Rounded-edge corner bevel shading: detect sharp 3D geometric corners on
    // buildings and props via screen-space normal curvature, then gently bend
    // the shading normal and wrap the diffuse terminator so boxy edges read as
    // chamfered, rounded stone/concrete/metal rather than razor-sharp CG corners.
    let w_dx_b = max(length(dpdx(in.world_pos)), 1e-4);
    let w_dy_b = max(length(dpdy(in.world_pos)), 1e-4);
    let dn_x = dpdx(n_n);
    let dn_y = dpdy(n_n);
    let geo_curv = 0.5 * (length(dn_x) / w_dx_b + length(dn_y) / w_dy_b);
    let bevel_fade = 1.0 - smoothstep(45.0, 120.0, in.view_z);
    let corner_bevel = smoothstep(0.18, 1.45, geo_curv) * bevel_fade;
    if (corner_bevel > 0.01) {
        let rounded_n = normalize(n_n + v * 0.28 + (dn_x + dn_y) * 0.22);
        n = normalize(mix(n, rounded_n, corner_bevel * 0.42));
    }
    var albedo = alb_s.rgb * in.tint_snow.rgb;
    // Greyscale `rough.jpg` packs (R == G == B) are roughness-only, not ARM;
    // treat their B channel as non-metallic so asphalt and stone never read as
    // rusted metal.
    let is_greyscale_rough = abs(arm.r - arm.b) < 0.04 && abs(arm.g - arm.b) < 0.04 && arm.b > 0.35;
    var ao = select(arm.r, 1.0, is_greyscale_rough);
    var rough = clamp(arm.g, 0.06, 0.98);
    var metallic = select(clamp(arm.b, 0.0, 1.0), 0.0, is_greyscale_rough);
    albedo *= mix(1.0, 0.52, clamp(interior_depth, 0.0, 1.0));

    // Outdoor sky-visibility / roof occlusion for dynamic snow accumulation.
    // The baked roof-height map covers [-64, 64]^2 around the origin; outside
    // that footprint treat the surface as unoccluded rather than clamping to an
    // edge texel (which falsely shadowed Chongqing CBD plazas).
    let map_uv = (in.world_pos.xz + vec2<f32>(64.0, 64.0)) / 128.0;
    let in_roof_map = all(map_uv >= vec2<f32>(0.0)) && all(map_uv <= vec2<f32>(1.0));
    let roof_y = textureSampleLevel(t_roof_height, s_linear, clamp(map_uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let under_roof = select(0.0, step(in.world_pos.y + 0.35, roof_y), in_roof_map);
    let snow_up = smoothstep(0.45, 0.85, n.y) * (1.0 - under_roof);
    let snow_w = select(max(in.tint_snow.w, 0.0), 0.0, cream > 0.5 || fol_weight(in.tint_snow) > 0.5);
    let snow_amt = snow_up * snow_w * clamp(0.35 + u_frame.sky_zenith.w * 0.65, 0.0, 1.0);
    albedo = mix(albedo, vec3<f32>(0.88, 0.92, 0.98), snow_amt);
    rough = mix(rough, 0.55, snow_amt);

    // ---- v0.2.8 cream butter-plaster family ---------------------------------
    // Warm off-white / cream / sand albedo with the pack's dark texels (glazing,
    // reveals, mullion shadows) graded to a deeper cream, so the facade keeps
    // its window rhythm. High roughness and zero metalness give the soft,
    // broad specular of the reference car body. This term lives in the building
    // PBR shader only; `post_grade.wgsl` is deliberately untouched.
    if (cream > 0.5) {
        let tone = in.tint_snow.rgb;
        let luma = dot(albedo, vec3<f32>(0.299, 0.587, 0.114));
        // Steep luma remap: the CC0 facade packs sit at 0.25-0.48 mean, so a
        // linear lift would flatten the window bands. 0.09 -> deep cream,
        // 0.52 -> the family's lit cream tone.
        albedo = tone * mix(0.20, 1.02, smoothstep(0.09, 0.52, luma));
        rough = clamp(max(rough, 0.82), 0.06, 0.98);
        metallic = 0.0;
    }

    // ---- World-space procedural weathering (texture-free) --------------------
    // Keep weathering grounded and physical: exempt emissive LED screens and
    // smooth architectural glass so white billboards never get blotchy dark
    // stains; gate rust drips to rough industrial iron so gold/bronze luxury
    // mullions stay crisp.
    let t_now = u_frame.cam_pos.w;
    let wp = in.world_pos;
    let wet = clamp(u_frame.weather.w, 0.0, 1.0);
    let vertical = 1.0 - smoothstep(0.25, 0.75, abs(n.y));
    let is_emissive_panel = max(in.tint_snow.r, max(in.tint_snow.g, in.tint_snow.b)) > 1.15
        || (has_mask && emission_mask > 0.15);
    let is_arch_glass = rough < 0.30 && metallic < 0.25;

    let geo_up = clamp(normalize(in.world_n).y * face_sign, 0.0, 1.0);

    // v0.2.20 (W3) crevice dirt + multi-scale world-anchored stone/concrete breakup.
    // Anchored to world coordinates and texture AO (never player foot height), so a
    // moving player cannot relocate a fixed wall stain.
    if (cream < 0.5 && !is_emissive_panel && !is_arch_glass) {
        let fine = vnoise2(vec2<f32>(wp.x + wp.z, wp.y) * 8.5 + vec2<f32>(7.0, 3.0));
        let macro_n = vnoise2(wp.xz * 0.37 + vec2<f32>(wp.y * 0.29, 1.7));
        let crevice = clamp(1.0 - ao, 0.0, 1.0);
        let grime_amt = (0.05 * (fine - 0.5) + 0.09 * (macro_n - 0.5) - crevice * 0.28)
            * select(0.45, 1.0, rough > 0.56);
        albedo *= clamp(1.0 - grime_amt, 0.74, 1.07);
        rough = clamp(rough + (fine - 0.5) * 0.07 * rough, 0.05, 0.98);
        // Matte ground stone: compress harsh high-frequency mineral speckle toward
        // the local mip-filtered tone while normal-map grain & geometry joints stay.
        if (geo_up > 0.85 && rough > 0.65) {
            let alb_blur = textureSampleLevel(t_albedo, s_linear, sample_uv, 3.0).rgb * in.tint_snow.rgb;
            albedo = mix(albedo, alb_blur, 0.62);
        }
    }

    // v0.2.20 (W5 glass occupancy): break identical curtain-wall barcodes with a
    // stable per-floor / per-bay interior occupancy hash on low-roughness glazing.
    if (rough < 0.34 && metallic < 0.5 && cream < 0.5 && !is_emissive_panel) {
        let fl = floor(wp.y / 3.9);
        let horiz_coord = wp.x * abs(n_n.z) + wp.z * abs(n_n.x);
        let bay = floor(horiz_coord / 1.65);
        let occ = hash21(vec2<f32>(fl * 7.13, bay * 3.71 + floor(wp.y / 120.0)));
        let blind = select(0.0, 0.15, occ > 0.78);
        let dark_room = select(0.0, -0.15, occ < 0.28);
        albedo *= 1.0 + blind + dark_room + (occ - 0.5) * 0.08;
        rough = clamp(rough + (occ - 0.5) * 0.045, 0.05, 0.45);
    }

    // v0.2.20 (W3) physically-based rust on weathered painted iron / steel:
    // oxide is a DIELECTRIC, so corrosion must drive metallic -> 0 and roughness
    // -> ~0.88 while depositing two-tone iron-oxide albedo along vertical drip
    // streaks and periodic sill/joint bands. Warm gold/bronze luxury metals and
    // architectural glass / LED emitters are exempt by finish and hue.
    let warm_luxury_metal = (albedo.r - albedo.b) > 0.12 && metallic > 0.40;
    let can_rust = cream < 0.5 && !is_emissive_panel && !is_arch_glass && !warm_luxury_metal
        && metallic > 0.30 && rough >= 0.40 && (vertical > 0.30 || geo_up > 0.5);
    if (can_rust) {
        let dn = vnoise2(vec2<f32>((wp.x + wp.z) * 5.2, wp.y * 0.26) + vec2<f32>(0.0, wet * 0.3));
        let rust_patch = vnoise2(vec2<f32>(wp.x * 2.3 + wp.z * 1.9, wp.y * 1.4));
        let joint_band = 1.0 - smoothstep(0.0, 0.24, abs(fract(wp.y * 0.24 + 0.12) - 0.5));
        let horiz_pool = geo_up * 0.22;
        let rust_noise = dn * 0.62 + rust_patch * 0.22 + joint_band * 0.24 + horiz_pool;
        let rust = smoothstep(0.60, 0.86, rust_noise) * 0.78;
        let oxide_col = mix(vec3<f32>(0.11, 0.048, 0.024), vec3<f32>(0.33, 0.135, 0.052), smoothstep(0.38, 0.76, rust_patch));
        albedo = mix(albedo, oxide_col, rust);
        rough = mix(rough, 0.88, rust);
        metallic = mix(metallic, 0.0, rust);
    }

    // v0.2.20 (W3) oil/grime pooling in authored road gutter basins (surface mask
    // R): darkens albedo and drops roughness so oil patches catch sky glints.
    if (has_mask && basin > 0.35 && geo_up > 0.65 && !is_emissive_panel) {
        let oil_n = vnoise2(wp.xz * 1.7 + vec2<f32>(4.2, 8.8));
        let oil = smoothstep(0.52, 0.85, oil_n) * basin;
        albedo *= 1.0 - 0.24 * oil;
        rough = mix(rough, 0.16, oil * 0.65);
    }

    if (cream < 0.5 && wet > 0.02 && vertical > 0.25) {
        let rp = vec2<f32>((wp.x + wp.z) * 4.5, wp.y * 1.1 - t_now * 1.9);
        let streak = smoothstep(0.63, 0.94, vnoise2(rp * vec2<f32>(2.2, 0.55)));
        albedo *= 1.0 - 0.26 * streak * wet;
        rough = mix(rough, 0.24, streak * wet * 0.7);
    }

    // Wet asphalt/puddles: darker diffuse, near-mirror roughness and animated ripples.
    // The pool weight uses the *geometric* up vector (not the normal-mapped one) so a
    // rough normal map can no longer fake water on a vertical wall or a cable. With a
    // packed surface mask, pooling additionally needs a high gutter/basin value and
    // respect for shelter (cover), which preserves dry wheel bands and dry thresholds.
    // Without the mask the previous up-facing weight is used unchanged.
    let cover = select(under_roof, max(cover_mask, under_roof), has_mask);
    // Subtle dry-weather tonal variation on upward-facing matte stone (plazas,
    // steps, pavers). Keep roughness completely matte when dry so the plaza
    // reads as rough carved stone rather than glossy; real rain handles wetness
    // in the `wet_up` block below.
    if (cream < 0.5 && metallic < 0.25 && geo_up > 0.75) {
        let damp_n = vnoise2(wp.xz * 0.13 + vec2<f32>(3.1, 7.4)) * 0.65
            + vnoise2(wp.xz * 0.42) * 0.35;
        let damp = smoothstep(0.48, 0.82, damp_n) * (1.0 - cover) * smoothstep(0.75, 0.95, geo_up);
        albedo *= 1.0 - 0.06 * damp;
    }
    var pool_w = smoothstep(0.3, 0.92, n.y);
    if (has_mask) {
        pool_w = smoothstep(0.72, 0.98, geo_up) * smoothstep(0.35, 0.80, basin) * (1.0 - cover);
    }
    // v0.3.1 hook: inc/wetness.wgsl (puddle mask; neutral stub)
    let wet_puddle = wet_puddle_mask(wp, wet);
    let wet_up = clamp(wet * pool_w + wet_puddle * wet * 0.65, 0.0, 1.0);
    if (wet_up > 0.02) {
        albedo *= 1.0 - 0.16 * wet_up;
        // Keep wet stone/plazas reading as damp rough stone rather than mirror glass
        // (only masked road puddles with `has_mask` drop to glossy water).
        let target_wet_rough = select(0.56, 0.12, has_mask);
        rough = mix(rough, target_wet_rough, wet_up * 0.75);
        let rp = wp.xz * 2.4 + vec2<f32>(t_now * 0.55, -t_now * 0.37);
        let ripple_a = cos(rp.x * 5.7);
        let ripple_b = cos((rp.x + rp.y) * 9.3 + t_now * 2.6);
        let rdx = ripple_a * 0.7 + 0.4 * ripple_b;
        let rdy = -sin(rp.y * 4.9) * 0.6 + 0.4 * ripple_b;
        n = normalize(n + vec3<f32>(rdx, 0.0, rdy) * (0.04 * wet_up));
    }
    // Keep upward-facing unmasked dielectric stone/pavers genuinely matte & stoney
    // even when a legacy `rough.jpg` packs low values.
    if (cream < 0.5 && metallic < 0.25 && geo_up > 0.75 && !has_mask && wet < 0.15) {
        rough = max(rough, 0.88);
    }

    // v0.2.21 (W6) rain-washed sheen breakup: the 0.88 dry matte floor above reads
    // as flat chalk across whole plazas at midday. A sparse macro-noise patch mask
    // (roughly 10-25% of paving area) dips roughness toward a damp-wash ~0.45 so
    // sunlit pavers catch sky sparkle like rain-washed cobblestones while most of
    // the stone stays dry matte. Applied AFTER the dry floor clamp so the patches
    // deliberately bypass it; real rain still owns the `wet_up` block above.
    var sheen_w = 0.0;
    if (cream < 0.5 && metallic < 0.25 && geo_up > 0.85 && rough > 0.70 && !has_mask && wet < 0.15) {
        let sheen_n = vnoise2(wp.xz * 0.19 + vec2<f32>(1.9, 5.3)) * 0.70
            + vnoise2(wp.xz * 0.53 + vec2<f32>(8.4, 2.6)) * 0.30;
        sheen_w = smoothstep(0.60, 0.74, sheen_n) * (1.0 - cover);
        rough = mix(rough, 0.45, sheen_w);
    }

    // ---- v0.3.1 material chunk hook chain ------------------------------------
    // Ground stack context: per-material flag, tile scale, view distance and
    // the world tangent frame (rotated by the stochastic tile transform for
    // ground surfaces). Non-ground materials evaluate the `is_ground < 0.5`
    // early-out in every `gd_*` function and stay neutral.
    let g_surf = GdSurface(
        select(0.0, 1.0, is_ground),
        g_tile,
        in.view_z,
        n,
        t_n,
        b_n,
        g_uv_dx,
        g_uv_dy,
    );
    // v0.3.1 hook: inc/ground_detail.wgsl
    let seam = gd_seam_factor(surf_uv, wp, s_linear, g_surf);
    albedo = gd_macro_albedo(albedo, wp, surf_uv, s_linear, g_surf) * seam;
    rough = gd_macro_roughness(rough, wp, surf_uv, s_linear, g_surf);
    n = gd_aggregate_normal(n, wp, surf_uv, s_linear, g_surf);
    // v0.3.1 layered material gates: ground keeps its own dedicated stack;
    // emissive panels, glass, polished metal and clearcoat surfaces stay clean.
    // `sl_w` / `dm_w` are 0.0 for those materials, which makes the chunk
    // functions return their inputs unchanged (bit-exact identity).
    let sl_w = select(1.0, 0.0, is_ground || is_emissive_panel || is_arch_glass || rough < 0.30 || is_clearcoat_flag);
    let dm_w = sl_w * (1.0 - smoothstep(18.0, 55.0, in.view_z));
    // v0.3.1 hook: inc/surface_layers.wgsl
    albedo = sl_albedo(albedo, wp, n, sl_w);
    rough = sl_roughness(rough, wp, sl_w);
    n = sl_normal(n, wp);
    // v0.3.1 hook: inc/detail_maps.wgsl
    albedo = dm_albedo(albedo, surf_uv, dm_w);
    n = dm_normal(n, surf_uv, dm_w);
    // v0.3.1 hook: inc/wetness.wgsl (orientation-gated surface response)
    let wet_hook = clamp(wet * mix(0.45, 1.0, pool_w), 0.0, 1.0);
    albedo = wet_surface_albedo(albedo, wet_hook);
    rough = wet_surface_roughness(rough, wet_hook);

    // Geometric normal-variance specular AA (Toksvig-style) to prevent shimmering
    // on thin metallic pinstripes, window mullions, and bevelled wet granite.
    let dndx = dpdx(n);
    let dndy = dpdy(n);
    let n_var = 0.5 * (dot(dndx, dndx) + dot(dndy, dndy));
    let kernel_rough2 = min(2.0 * n_var, 0.18);
    rough = clamp(sqrt(rough * rough + kernel_rough2), 0.06, 0.98);

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    var lo = vec3<f32>(0.0);
    // v0.3.1 clearcoat (WS-P1D): `tint_snow.w in [-0.5, 0)` encodes the coat
    // weight (`w = -0.5 * weight`); `cc_w == 0` for every uncoated material.
    let cc_w = cc_weight(in.tint_snow);
    let cc_rough = CC_DEFAULT_ROUGHNESS;
    let cc_f0 = vec3<f32>(CC_F0_SCALAR);

    let cap_active = u_frame.player_shadow_a.w > 0.5;
    let hips_p = u_frame.player_shadow_a.xyz;
    let head_p = u_frame.player_shadow_b.xyz;
    let foot_l = u_frame.player_foot_l.xyz;
    let foot_r = u_frame.player_foot_r.xyz;
    let ground_y = u_frame.player_foot_l.w;
    let cap_lo = vec3<f32>(hips_p.x, ground_y + 0.08, hips_p.z);
    let cap_hi = head_p + vec3<f32>(0.0, 0.06, 0.0);
    let outside_player = !cap_active || dist_point_seg_sq(in.world_pos, cap_lo, cap_hi) > 0.09;

    // Directional Sun Light + CSM
    // Cream surfaces use a small wrap term (0.18) on the diffuse lobe only: the
    // terminator rolls off instead of cutting, which is the butter-like read of
    // the reference. `n_dot_l` stays the true cosine for specular and shadows.
    let l_sun = normalize(u_frame.sun_dir.xyz);
    let n_dot_l = max(dot(n, l_sun), 0.0);
    let wrap_amt = max(cream * 0.18, corner_bevel * 0.26);
    let wrap_l = clamp((n_dot_l + wrap_amt) / (1.0 + wrap_amt), 0.0, 1.0);
    let spec_soft = mix(1.0, 0.65, cream);
    if (wrap_l > 0.0 && u_frame.sun_dir.w > 0.0) {
        let shadow = sample_csm(in.world_pos + n * 0.015, in.view_z, max(n_dot_l, 0.02)) * pom_shadow;
        let h = normalize(v + l_sun);
        let ndf = distribution_ggx(max(dot(n, h), 0.0), rough);
        let g = geometry_smith(max(dot(n, v), 0.0), max(n_dot_l, 0.02), rough);
        let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
        let spec = min((ndf * g * f) / (4.0 * max(dot(n, v), 0.0) * max(n_dot_l, 0.02) + 0.001), vec3<f32>(8.0));
        let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
        let rad = u_frame.sun_color.rgb * u_frame.sun_dir.w * shadow;
        lo += (kd * albedo / PI * wrap_l + spec * n_dot_l * spec_soft) * rad;
        if (cc_w > 0.0) {
            lo += cc_specular(n, v, l_sun, cc_rough, cc_f0, cc_w) * rad;
        }
    }

    // Local point lights (indoor lamps, neon canopies, vehicle taillights, explosions)
    let is_wet_puddle = n.y > 0.75 && rough < 0.22;
    let num_lights = u_frame.probe_grid_dims.w;
    for (var i = 0u; i < num_lights; i++) {
        let lt = u_lights[i];
        let to_l = lt.pos_radius.xyz - in.world_pos;
        let dist = length(to_l);
        if (dist < lt.pos_radius.w && dist > 0.01) {
            let l = to_l / dist;
            let nl_raw = max(dot(n, l), 0.0);
            let nl = clamp((nl_raw + cream * 0.25) / (1.0 + cream * 0.25), 0.0, 1.0);
            if (nl > 0.0) {
                let falloff = pow(clamp(1.0 - dist / lt.pos_radius.w, 0.0, 1.0), 2.0);
                let h = normalize(v + l);
                let ndf = distribution_ggx(max(dot(n, h), 0.0), rough);
                let g = geometry_smith(max(dot(n, v), 0.0), max(nl_raw, 0.02), rough);
                let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
                var spec = min((ndf * g * f) / (4.0 * max(dot(n, v), 0.0) * max(nl_raw, 0.02) + 0.001), vec3<f32>(8.0));
                if (is_wet_puddle) {
                    spec *= 2.4;
                }
                let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
                var rad = lt.color_int.rgb * lt.color_int.w * falloff;
                if (cap_active && outside_player && dist > 0.15) {
                    let d_ray = ray_capsule_dist(in.world_pos + n * 0.03, l, dist - 0.1, cap_lo, cap_hi);
                    let occ = smoothstep(0.14, 0.36, d_ray);
                    rad *= mix(0.18, 1.0, occ);
                }
                lo += (kd * albedo / PI * nl + spec * nl_raw * spec_soft) * rad;
                if (cc_w > 0.0) {
                    lo += cc_specular(n, v, l, cc_rough, cc_f0, cc_w) * rad;
                }
            }
        }
    }

    // Tactical flashlight: unshadowed spotlight cone (dust in the beam is handled
    // volumetrically in froxel_volumetrics.wgsl).
    if (u_frame.spot_color.w > 0.001) {
        let to_f = in.world_pos - u_frame.spot_pos.xyz;
        let dist = length(to_f);
        if (dist > 0.03 && dist < u_frame.spot_pos.w) {
            let l = -to_f / dist;
            let cone = smoothstep(u_frame.spot_dir.w, u_frame.spot_dir.w + 0.05, dot(to_f / dist, normalize(u_frame.spot_dir.xyz)));
            let nl_raw = max(dot(n, l), 0.0);
            let nl = clamp((nl_raw + cream * 0.25) / (1.0 + cream * 0.25), 0.0, 1.0);
            if (cone > 0.001 && nl > 0.0) {
                let falloff = cone * pow(clamp(1.0 - dist / u_frame.spot_pos.w, 0.0, 1.0), 1.7);
                let h = normalize(v + l);
                let ndf = distribution_ggx(max(dot(n, h), 0.0), rough);
                let g = geometry_smith(max(dot(n, v), 0.0), max(nl_raw, 0.02), rough);
                let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
                let spec = (ndf * g * f) / (4.0 * max(dot(n, v), 0.0) * max(nl_raw, 0.02) + 0.001);
                let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
                lo += (kd * albedo / PI * nl + spec * nl_raw * spec_soft) * u_frame.spot_color.rgb * u_frame.spot_color.w * falloff;
                if (cc_w > 0.0) {
                    lo += cc_specular(n, v, l, cc_rough, cc_f0, cc_w)
                        * u_frame.spot_color.rgb * u_frame.spot_color.w * falloff;
                }
            }
        }
    }

    // Dynamic GI Probes + Hemisphere Sky/Ground Fill + Sky Reflection.
    let hemi = n.y * 0.5 + 0.5;
    let sky_fill = mix(u_frame.sky_horizon.rgb * 0.40, u_frame.sky_zenith.rgb * 0.52, hemi);
    let ground_bounce = u_frame.sky_horizon.rgb * 0.22;
    let env_hemi = mix(ground_bounce, sky_fill, hemi);
    // Blend smoothly from valid in-volume GI probes to `env_hemi` outside the
    // volume, and allow shaded probes under roofs/stairs to dip below full sky
    // fill so covered entrances show readable indirect contrast.
    let p_dims = vec3<f32>(u_frame.probe_grid_dims.xyz);
    let p_cell = u_frame.probe_grid_min.w;
    let p_rel = (in.world_pos - u_frame.probe_grid_min.xyz) / p_cell;
    let p_margin = min(
        min(min(p_rel.x, p_dims.x - 1.0 - p_rel.x), min(p_rel.y, p_dims.y - 1.0 - p_rel.y)),
        min(p_rel.z, p_dims.z - 1.0 - p_rel.z)
    );
    let gi_valid = clamp(p_margin / 1.0, 0.0, 1.0);
    let gi_raw = clamp(sample_gi_probes(in.world_pos, n), env_hemi * 0.35, vec3<f32>(1.35));
    let gi_irr = mix(env_hemi * 0.85, gi_raw, gi_valid);
    // v0.2.20 (W1) Schlick Fresnel + architectural skyline reflections on smooth
    // glazing/metal only; matte stone keeps a soft sky sheen (rough surfaces must
    // not mirror high-contrast skyline silhouettes at grazing angles).
    let f_env = fresnel_schlick(max(dot(n, v), 0.0), f0) * pow(clamp(1.0 - rough, 0.0, 1.0), 1.6);
    let kd_env = (1.0 - f_env) * (1.0 - metallic);
    let refl_dir = reflect(-v, n);
    let gloss = 1.0 - smoothstep(0.08, 0.26, rough);
    // Analytic skyline reflections belong on vertical glass/metal facades,
    // never mirrored across flat horizontal stone plazas.
    let skyline_mask = gloss * (1.0 - smoothstep(0.45, 0.75, geo_up));
    let sky_grad = mix(u_frame.sky_horizon.rgb, u_frame.sky_zenith.rgb, clamp(refl_dir.y * 0.5 + 0.5, 0.0, 1.0));
    let city_env = eval_skyline_reflection(refl_dir);
    let ground_soften = 1.0 - geo_up * select(0.55, 0.88, rough > 0.50);
    var spec_env = mix(sky_grad * 0.52, city_env, skyline_mask * 0.90) * (1.0 - rough * 0.55) * (1.0 - cover * 0.75) * ground_soften;
    if (is_arch_glass) {
        spec_env = spec_env * 1.28;
    }
    // v0.2.21 (W6): sheen patches lift the sky specular so damp paver patches
    // actually catch the bright midday dome. Skyline mirroring stays off: the
    // patches keep rough >= 0.45, so `gloss`/`skyline_mask` remain zero.
    spec_env = spec_env * (1.0 + sheen_w * 1.2);
    // v0.3.1 hook: inc/clearcoat.wgsl (coat env reflection; neutral at cc_w == 0)
    if (cc_w > 0.0) {
        let cc_f_env = cc_fresnel(clamp(dot(n, v), 0.0, 1.0), cc_f0);
        let cc_env = mix(sky_grad, city_env, skyline_mask * 0.90) * cc_f_env;
        spec_env = cc_apply_energy(spec_env, cc_env * (1.0 - rough * 0.25), cc_w);
    }
    let env_strength = clamp(u_frame.debug_params.z, 0.0, 1.0);
    if (env_strength > 0.001) {
        let card = eval_street_env(refl_dir);
        let card_weight = env_strength * mix(0.50, 0.24, gloss);
        spec_env = mix(spec_env, card * (0.78 + 0.22 * gloss), card_weight);
    }
    var ambient = (kd_env * albedo * gi_irr + f_env * spec_env) * ao;
    // v0.2.20 (GTA VI warm ground bounce): sunlit paving and sky bounce back into
    // vertical shaded facades so shaded stone/canyons never crush to black slabs.
    let wall_fac = 1.0 - abs(in.world_n.y);
    let bounce_strength = clamp(u_frame.sun_dir.w, 0.0, 2.0);
    let facade_bounce = albedo * (u_frame.sky_horizon.rgb * 0.42 + u_frame.sun_color.rgb * 0.16 * bounce_strength)
        * wall_fac * (1.0 - metallic) * select(1.0, 0.0, is_emissive_panel) * ao * 0.65;
    ambient += facade_bounce;
    if (cap_active && n.y > 0.45 && in.world_pos.y <= ground_y + 0.035) {
        let dl = length(in.world_pos.xz - foot_l.xz);
        let hyl = max(foot_l.y - in.world_pos.y, 0.0);
        let ao_l = 1.0 - 0.62 * exp(-(dl * dl) / 0.055) * exp(-hyl * 4.5);
        let dr = length(in.world_pos.xz - foot_r.xz);
        let hyr = max(foot_r.y - in.world_pos.y, 0.0);
        let ao_r = 1.0 - 0.62 * exp(-(dr * dr) / 0.055) * exp(-hyr * 4.5);
        let dh = length(in.world_pos.xz - hips_p.xz);
        let hyh = max(hips_p.y - 0.9 - in.world_pos.y, 0.0);
        let ao_h = 1.0 - 0.32 * exp(-(dh * dh) / 0.28) * exp(-hyh * 1.4);
        ambient *= ao_l * ao_r * ao_h;
    }
    // Sign emission: the HDR tint still supplies the colour, but the optional mask
    // limits it to the lettering so the sign housing stays dirty/dark and the glyph
    // shapes survive exposure and bloom. Without the mask this is the old panel-wide
    // emission (fallback = 1.0).
    let letter = select(1.0, emission_mask, has_mask);
    // v0.2.20 (W2) daylight practical control: warm-white lamp globes (all tint
    // channels > 1.4, e.g. 3.8/3.3/2.5) are unlit frosted glass at noon and reach
    // full HDR emission at dusk; colored LEDs stay legible but lose neon wash.
    let tod_h = u_frame.sun_color.w;
    let day_fac = smoothstep(7.5, 9.5, tod_h) * (1.0 - smoothstep(16.5, 18.8, tod_h));
    let tint_min = min(in.tint_snow.r, min(in.tint_snow.g, in.tint_snow.b));
    let is_practical_bulb = tint_min > 1.4;
    let day_emissive_scale = select(mix(1.0, 0.50, day_fac), mix(1.0, 0.11, day_fac), is_practical_bulb);
    var emissive = max(in.tint_snow.rgb - vec3<f32>(1.4), vec3<f32>(0.0)) * alb_s.rgb * letter * day_emissive_scale;
    // v0.3.2 hook: inc/interior_parallax.wgsl (fake 3D rooms inside skyscraper windows)
    if (!is_emissive_panel && cream < 0.5) {
        emissive += ip_eval_window(in.world_pos, in.world_n, v, rough, metallic, u_frame.cam_pos.xyz, day_fac);
    }
    // v0.3.2 hook: inc/emissive.wgsl (kinetic LED shimmer/flicker + soft-knee clamp)
    emissive = em_kinetic_neon(emissive, in.world_pos, u_frame.cam_pos.w);

    // v0.3.1 hook: inc/foliage.wgsl (translucency gated by fol_weight)
    let fol_w = fol_weight(in.tint_snow);
    lo += fol_translucency(albedo, n_dot_l) * fol_w;

    var final_col = clamp(lo + ambient + emissive, vec3<f32>(0.0), vec3<f32>(12.0));
    let fog_t = mist_weight(in.view_z);
    // Aerial perspective colour: cool shadow-side in-scatter near camera, warm
    // sunlit haze far, lifted toward humid Chongqing river-basin slate-cyan in the
    // far band (scaled by sky luminance so night never glows bright cyan).
    let mist_far_t = smoothstep(max(u_frame.atmosphere.x, 0.0), max(u_frame.atmosphere.z, 0.002), in.view_z);
    let mist_near_col = u_frame.fog_shadow.rgb * 0.84 + u_frame.sky_horizon.rgb * 0.10;
    let mist_far_col = mix(u_frame.fog_color.rgb * 0.88, u_frame.sky_horizon.rgb * 0.96, 0.55);
    let sky_luma = dot(u_frame.sky_horizon.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let river_haze = vec3<f32>(0.55, 0.67, 0.78) * (0.14 + sky_luma * 1.05);
    let fog_base = mix(mist_near_col, mist_far_col, mist_far_t);
    let fog_col = mix(fog_base, river_haze, 0.12 + 0.34 * mist_far_t);
    // Subtle aerial chroma desaturation so distant facades harmonize into the
    // warm sunset haze and godrays without harsh raw primary color pops.
    let fc_luma = dot(final_col, vec3<f32>(0.299, 0.587, 0.114));
    final_col = mix(final_col, vec3<f32>(fc_luma), fog_t * 0.34);
    final_col = mix(final_col, fog_col, fog_t);

    // Screen-space curvature lift: softly rounds boxy building corners and prop
    // edges with a subtle chamfer highlight, weighted by grazing angle so flat
    // panels stay clean while corners catch warm sky/sunset rim sheen.
    let curvature = geo_curv;
    let edge = smoothstep(0.20, 1.85, curvature);
    let grazing = 1.0 - clamp(abs(dot(n_n, v)), 0.0, 1.0);
    let base_bevel_gain = 0.16 + metallic * 0.65;
    let edge_lift = min(edge * base_bevel_gain * (1.15 - rough * 0.40) * (0.28 + 0.72 * grazing), 0.85);
    let edge_tint = mix(u_frame.sky_horizon.rgb * 0.75 + u_frame.sun_color.rgb * 0.35, vec3<f32>(1.0), 0.25);
    final_col += edge_tint * edge_lift * (0.32 + 0.72 * wet) * 0.28;

    // Cream edge shading: a gentle, warm roll-off along the rounded silhouette
    // and parapet returns, replacing the neon metal rim with a soft plaster
    // sheen. The rounded ring geometry supplies the curvature this reads from.
    if (cream > 0.5) {
        let soft_rim = pow(clamp(1.0 - abs(dot(n_n, v)), 0.0, 1.0), 2.2);
        final_col += mix(u_frame.sky_horizon.rgb, in.tint_snow.rgb, 0.55) * (0.03 * soft_rim);
    }

    let bt = clamp(u_frame.player_foot_r.w, 0.0, 1.0);
    let is_bt_target = in.tint_snow.w < -1.5;
    if (bt > 0.01) {
        if (is_bt_target) {
            let rim = pow(clamp(1.0 - max(dot(n_n, v), 0.0), 0.0, 1.0), 1.8);
            final_col += (vec3<f32>(4.2, 0.48, 0.14) * rim + vec3<f32>(0.55, 0.08, 0.02)) * bt;
        } else {
            let lum = dot(final_col, vec3<f32>(0.299, 0.587, 0.114));
            final_col = mix(final_col, vec3<f32>(lum), 0.50 * bt);
        }
    }

    // Workstream I diagnostic views. They bypass lighting so the value shown is the
    // actual shading input (the composite pass skips tonemapping while one is active).
    let debug_view = u_frame.debug_params.x;
    if (debug_view > 0.5) {
        var dbg = vec3<f32>(0.0);
        if (debug_view < 1.5) {
            dbg = vec3<f32>(rough);
        } else if (debug_view < 2.5) {
            dbg = emissive;
        } else if (debug_view < 3.5) {
            dbg = vec3<f32>(cover);
        } else if (debug_view < 4.5) {
            dbg = vec3<f32>(wet_up);
        } else if (debug_view < 5.5) {
            // R = geometric up, G = basin, B = shelter cover.
            dbg = vec3<f32>(geo_up, basin, cover);
        } else {
            dbg = eval_street_env(n) * 0.25;
        }
        return vec4<f32>(dbg, 1.0);
    }

    return vec4<f32>(final_col, alb_s.a);
}
