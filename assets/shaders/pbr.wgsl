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

@group(2) @binding(0) var<uniform> u_model: ModelUniform;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_n: vec3<f32>,
    @location(2) world_t: vec3<f32>,
    @location(3) world_b: vec3<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) view_z: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let wp = (u_model.model * vec4<f32>(in.pos, 1.0)).xyz;
    let n_mat = mat3x3<f32>(
        u_model.model[0].xyz,
        u_model.model[1].xyz,
        u_model.model[2].xyz,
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
    return out;
}

const PI: f32 = 3.14159265;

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

/// 9-tap rotated-PCF lookup for one cascade. The rotation is derived from the world
/// position (not screen space) so the penumbra pattern is stable while the camera moves.
fn sample_cascade(cascade: u32, world_pos: vec3<f32>, bias: f32, rot: f32) -> f32 {
    let sc = u_frame.cascade_mats[cascade] * vec4<f32>(world_pos, 1.0);
    let proj = sc.xyz / sc.w;
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, -proj.y * 0.5 + 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }
    let texel = 1.0 / f32(textureDimensions(t_csm).x);
    let cs = cos(rot);
    let sn = sin(rot);
    let r0 = vec2<f32>(cs, sn);
    let r1 = vec2<f32>(-sn, cs);
    var acc = textureSampleCompareLevel(t_csm, s_csm, uv, i32(cascade), proj.z - bias);
    // 8 directions on a ring -> soft 2-texel penumbra without visible box stepping
    for (var i = 0u; i < 8u; i++) {
        let ang = f32(i) * 0.785398163;
        let dir = vec2<f32>(cos(ang), sin(ang));
        let off = vec2<f32>(dot(dir, r0), dot(dir, r1)) * texel * 1.55;
        acc += textureSampleCompareLevel(t_csm, s_csm, uv + off, i32(cascade), proj.z - bias);
    }
    return acc / 9.0;
}

fn sample_csm(world_pos: vec3<f32>, view_z: f32, n_dot_l: f32) -> f32 {
    var cascade = 3u;
    if (view_z < u_frame.cascade_splits.x) {
        cascade = 0u;
    } else if (view_z < u_frame.cascade_splits.y) {
        cascade = 1u;
    } else if (view_z < u_frame.cascade_splits.z) {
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
    if (cascade < 3u && view_z > fade_start) {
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
    return max(irr, vec3<f32>(0.02));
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

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    let face_sign = select(-1.0, 1.0, front_facing);
    let n_n = normalize(in.world_n) * face_sign;
    let t_n = normalize(in.world_t);
    let b_n = normalize(in.world_b);
    let v = normalize(u_frame.cam_pos.xyz - in.world_pos);

    var sample_uv = in.uv;
    if (u_model.tint_snow.w < -0.5 && u_model.tint_snow.w > -1.5) {
        let v_ts = vec3<f32>(dot(v, t_n), dot(v, b_n), max(dot(v, n_n), 0.24));
        let p_step = vec2<f32>(v_ts.x, -v_ts.y) / v_ts.z * (0.18 / 5.0);
        var cur_uv = in.uv;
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
    }

    let alb_s = textureSample(t_albedo, s_linear, sample_uv);
    if (alb_s.a < 0.45) {
        discard;
    }
    let n_ts = textureSample(t_normal, s_linear, sample_uv).xyz * 2.0 - 1.0;
    let arm = textureSample(t_arm, s_linear, sample_uv);

    let tbn = mat3x3<f32>(t_n, b_n, n_n);
    var n = normalize(tbn * n_ts);
    var albedo = alb_s.rgb * u_model.tint_snow.rgb;
    var ao = arm.r;
    var rough = clamp(arm.g, 0.06, 0.98);
    let metallic = clamp(arm.b, 0.0, 1.0);

    // Outdoor sky-visibility / roof occlusion for dynamic snow accumulation
    let map_uv = (in.world_pos.xz + vec2<f32>(64.0, 64.0)) / 128.0;
    let roof_y = textureSampleLevel(t_roof_height, s_linear, map_uv, 0.0).r;
    let under_roof = step(in.world_pos.y + 0.35, roof_y);
    let snow_up = smoothstep(0.45, 0.85, n.y) * (1.0 - under_roof);
    let snow_amt = snow_up * max(u_model.tint_snow.w, 0.0) * clamp(0.35 + u_frame.sky_zenith.w * 0.65, 0.0, 1.0);
    albedo = mix(albedo, vec3<f32>(0.88, 0.92, 0.98), snow_amt);
    rough = mix(rough, 0.55, snow_amt);

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    var lo = vec3<f32>(0.0);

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
    let l_sun = normalize(u_frame.sun_dir.xyz);
    let n_dot_l = max(dot(n, l_sun), 0.0);
    if (n_dot_l > 0.0 && u_frame.sun_dir.w > 0.0) {
        let shadow = sample_csm(in.world_pos + n * 0.015, in.view_z, n_dot_l);
        let h = normalize(v + l_sun);
        let ndf = distribution_ggx(max(dot(n, h), 0.0), rough);
        let g = geometry_smith(max(dot(n, v), 0.0), n_dot_l, rough);
        let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
        let spec = (ndf * g * f) / (4.0 * max(dot(n, v), 0.0) * n_dot_l + 0.001);
        let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
        let rad = u_frame.sun_color.rgb * u_frame.sun_dir.w * shadow;
        lo += (kd * albedo / PI + spec) * rad * n_dot_l;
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
            let nl = max(dot(n, l), 0.0);
            if (nl > 0.0) {
                let falloff = pow(clamp(1.0 - dist / lt.pos_radius.w, 0.0, 1.0), 2.0);
                let h = normalize(v + l);
                let ndf = distribution_ggx(max(dot(n, h), 0.0), rough);
                let g = geometry_smith(max(dot(n, v), 0.0), nl, rough);
                let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
                var spec = (ndf * g * f) / (4.0 * max(dot(n, v), 0.0) * nl + 0.001);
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
                lo += (kd * albedo / PI + spec) * rad * nl;
            }
        }
    }

    // Dynamic GI Probes + Sky Reflection approximation
    let gi_irr = sample_gi_probes(in.world_pos, n);
    let f_env = fresnel_schlick(max(dot(n, v), 0.0), f0);
    let kd_env = (1.0 - f_env) * (1.0 - metallic);
    let spec_env = mix(u_frame.sky_horizon.rgb, u_frame.sky_zenith.rgb, clamp(reflect(-v, n).y * 0.5 + 0.5, 0.0, 1.0)) * (1.0 - rough) * 0.45 * (1.0 - under_roof * 0.75);
    var ambient = (kd_env * albedo * gi_irr + f_env * spec_env) * ao;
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
    let emissive = max(u_model.tint_snow.rgb - vec3<f32>(1.4), vec3<f32>(0.0)) * alb_s.rgb;

    var final_col = lo + ambient + emissive;
    let fog_t = clamp((in.view_z - 22.0) / 115.0, 0.0, 0.65);
    let fog_col = mix(u_frame.sky_horizon.rgb * 0.65, vec3<f32>(0.06, 0.13, 0.20), 0.5);
    final_col = mix(final_col, fog_col, fog_t);

    let bt = clamp(u_frame.player_foot_r.w, 0.0, 1.0);
    let is_bt_target = u_model.tint_snow.w < -1.5;
    if (bt > 0.01) {
        if (is_bt_target) {
            let rim = pow(clamp(1.0 - max(dot(n_n, v), 0.0), 0.0, 1.0), 1.8);
            final_col += (vec3<f32>(4.2, 0.48, 0.14) * rim + vec3<f32>(0.55, 0.08, 0.02)) * bt;
        } else {
            let lum = dot(final_col, vec3<f32>(0.299, 0.587, 0.114));
            final_col = mix(final_col, vec3<f32>(lum), 0.50 * bt);
        }
    }

    return vec4<f32>(final_col, 1.0);
}
