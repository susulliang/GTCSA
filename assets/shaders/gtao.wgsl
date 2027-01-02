@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var t_depth: texture_depth_2d;
@group(0) @binding(2) var t_ao: texture_2d<f32>;
@group(0) @binding(3) var s_linear: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    out.clip_pos = vec4<f32>(pos[vid], 0.0, 1.0);
    out.uv = vec2<f32>(pos[vid].x * 0.5 + 0.5, 0.5 - pos[vid].y * 0.5);
    return out;
}

fn load_depth_uv(uv: vec2<f32>) -> f32 {
    let dims = textureDimensions(t_depth);
    let px = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0), vec2<i32>(dims) - 1);
    return textureLoad(t_depth, px, 0);
}

fn reconstruct_world(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let w = u_frame.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
    return w.xyz / w.w;
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn fs_gtao_contact(in: VsOut) -> @location(0) vec4<f32> {
    let d0 = load_depth_uv(in.uv);
    if (d0 >= 0.99985) {
        return vec4<f32>(1.0, 1.0, 0.0, 1.0);
    }
    let dims = vec2<f32>(textureDimensions(t_depth));
    let texel = 1.0 / dims;
    let wp = reconstruct_world(in.uv, d0);

    // Edge-aware world normal via closest depth neighbor
    let dl = load_depth_uv(in.uv - vec2<f32>(texel.x, 0.0));
    let dr = load_depth_uv(in.uv + vec2<f32>(texel.x, 0.0));
    let du = load_depth_uv(in.uv - vec2<f32>(0.0, texel.y));
    let dd = load_depth_uv(in.uv + vec2<f32>(0.0, texel.y));

    let dx_p = select(
        reconstruct_world(in.uv + vec2<f32>(texel.x, 0.0), dr) - wp,
        wp - reconstruct_world(in.uv - vec2<f32>(texel.x, 0.0), dl),
        abs(dl - d0) < abs(dr - d0)
    );
    let dy_p = select(
        reconstruct_world(in.uv + vec2<f32>(0.0, texel.y), dd) - wp,
        wp - reconstruct_world(in.uv - vec2<f32>(0.0, texel.y), du),
        abs(du - d0) < abs(dd - d0)
    );
    let n_raw = cross(dy_p, dx_p);
    let n_len = length(n_raw);
    if (n_len < 1e-6) {
        return vec4<f32>(1.0, 1.0, 0.0, 1.0);
    }
    let n = n_raw / n_len;
    let dist_cam = length(u_frame.cam_pos.xyz - wp);

    // 1. Half-res GTAO (directions x steps driven by the quality preset).
    // Tighter radius and falloff reduce dark halos behind thin street furniture.
    let dirs = u32(clamp(u_frame.quality0.x, 1.0, 6.0));
    let steps = u32(clamp(u_frame.quality0.y, 1.0, 4.0));
    let noise = hash12(in.clip_pos.xy) * 6.283185;
    let world_radius = clamp(0.65 + dist_cam * 0.02, 0.65, 1.75);
    let proj_scale = 1.15 / max(dist_cam, 0.6);
    let uv_radius = clamp(world_radius * proj_scale, 0.008, 0.085);

    var ao_sum = 0.0;
    for (var dir_i = 0u; dir_i < dirs; dir_i++) {
        let ang = noise + f32(dir_i) * (6.283185 / f32(dirs));
        let dir2 = vec2<f32>(cos(ang), sin(ang));
        var max_h = 0.0;
        for (var s = 1u; s <= steps; s++) {
            let frac = f32(s) / f32(steps);
            let suv = clamp(in.uv + dir2 * (uv_radius * frac), vec2<f32>(0.002), vec2<f32>(0.998));
            let sd = load_depth_uv(suv);
            if (sd < 0.99985) {
                let swp = reconstruct_world(suv, sd);
                let delta = swp - wp;
                let dlen = length(delta);
                if (dlen > 0.02 && dlen < world_radius * 1.1) {
                    let falloff = 1.0 - smoothstep(world_radius * 0.25, world_radius * 1.1, dlen);
                    let h = clamp(dot(delta / dlen, n) - 0.1, 0.0, 1.0) * falloff;
                    max_h = max(max_h, h);
                }
            }
        }
        ao_sum += 1.0 - max_h;
    }
    let ao = clamp(pow(ao_sum / f32(dirs), 1.35), 0.18, 1.0);

    // 2. Cheap 8-step Screen-Space Contact Shadows along the sun direction.
    // Active within 35 m with smooth distance fade and 0.02..0.45 m thickness
    // rejection plus positive surface-height test so sunlit flat ground never
    // darkens spuriously. Stored in `.g` to match composite's `ao_contact.rg`.
    const CONTACT_STEPS: u32 = 8u;
    const CONTACT_MAX_DIST: f32 = 35.0;
    const CONTACT_RAY_LEN: f32 = 0.65;
    const CONTACT_THICKNESS_MIN: f32 = 0.02;
    const CONTACT_THICKNESS_MAX: f32 = 0.45;

    var contact = 1.0;
    let sun_len = length(u_frame.sun_dir.xyz);
    let contact_enabled = u_frame.quality0.z > 0.5;
    if (contact_enabled && dist_cam < CONTACT_MAX_DIST && sun_len > 0.001 && u_frame.sun_dir.w > 0.05) {
        let sun_dir = u_frame.sun_dir.xyz / sun_len;
        let n_dot_l = dot(n, sun_dir);
        if (n_dot_l > 0.05) {
            let dist_fade = 1.0 - smoothstep(22.0, CONTACT_MAX_DIST, dist_cam);
            let grazing_fade = smoothstep(0.05, 0.22, n_dot_l);
            let normal_bias = clamp(0.015 + dist_cam * 0.0008, 0.015, 0.045);
            let jitter = hash12(in.clip_pos.xy + vec2<f32>(19.3, 7.1));
            var max_occ = 0.0;
            for (var st = 1u; st <= CONTACT_STEPS; st++) {
                let step_t = (f32(st) - 0.5 + jitter * 0.45) / f32(CONTACT_STEPS);
                // Front-load steps to resolve tight bollard/shoe/tire/curb seams.
                let t = CONTACT_RAY_LEN * (step_t * step_t * 0.45 + step_t * 0.55);
                let rwp = wp + sun_dir * t + n * normal_bias;
                let clip = u_frame.view_proj * vec4<f32>(rwp, 1.0);
                if (clip.w > 0.001) {
                    let ndc = clip.xyz / clip.w;
                    let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
                    if (suv.x > 0.002 && suv.x < 0.998 && suv.y > 0.002 && suv.y < 0.998 && ndc.z > 0.0 && ndc.z < 1.0) {
                        let sd = load_depth_uv(suv);
                        if (sd < 0.99985 && sd < ndc.z - 0.0001) {
                            let swp = reconstruct_world(suv, sd);
                            let thickness = length(rwp - u_frame.cam_pos.xyz) - length(swp - u_frame.cam_pos.xyz);
                            let height_above = dot(swp - wp, n);
                            if (thickness >= CONTACT_THICKNESS_MIN && thickness <= CONTACT_THICKNESS_MAX && height_above > CONTACT_THICKNESS_MIN) {
                                let thick_fade = 1.0 - smoothstep(0.28, CONTACT_THICKNESS_MAX, thickness);
                                let step_fade = 1.0 - smoothstep(0.55, 1.0, step_t);
                                let edge_fade = smoothstep(0.005, 0.04, min(min(suv.x, 1.0 - suv.x), min(suv.y, 1.0 - suv.y)));
                                let occ = clamp(thick_fade * edge_fade * (0.65 + 0.35 * step_fade), 0.0, 1.0);
                                max_occ = max(max_occ, occ);
                                if (max_occ > 0.92) {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            let strength = 0.72 * dist_fade * grazing_fade;
            contact = clamp(1.0 - max_occ * strength, 0.28, 1.0);
        }
    }
    return vec4<f32>(ao, contact, 0.0, 1.0);
}

fn linear_depth_uv(uv: vec2<f32>, depth: f32) -> f32 {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let inv_w = u_frame.inv_view_proj[0].w * ndc.x
        + u_frame.inv_view_proj[1].w * ndc.y
        + u_frame.inv_view_proj[2].w * depth
        + u_frame.inv_view_proj[3].w;
    return 1.0 / max(abs(inv_w), 1e-6);
}

@fragment
fn fs_ao_blur(in: VsOut) -> @location(0) vec4<f32> {
    let center_d = load_depth_uv(in.uv);
    if (center_d >= 0.99985) {
        return vec4<f32>(1.0, 1.0, 0.0, 1.0);
    }
    let center_lin = linear_depth_uv(in.uv, center_d);
    let ao_dims = vec2<f32>(textureDimensions(t_ao));
    let texel = 1.0 / ao_dims;

    var sum = vec2<f32>(0.0);
    var wsum = 0.0;
    let bilateral = u_frame.quality0.w > 0.5;
    // Always apply linear-depth bilateral rejection so thin furniture (bollards,
    // poles, bench legs) never bleeds dark corner halos across depth edges;
    // Ultra tightens both depth tolerance and spatial kernel further.
    let depth_sigma = max(0.05, center_lin * select(0.032, 0.018, bilateral));
    let spatial_k = select(0.36, 0.48, bilateral);
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let suv = clamp(in.uv + vec2<f32>(f32(x), f32(y)) * texel, vec2<f32>(0.001), vec2<f32>(0.999));
            let sd = load_depth_uv(suv);
            if (sd >= 0.99985) {
                continue;
            }
            let rel_d = abs(linear_depth_uv(suv, sd) - center_lin) / depth_sigma;
            let depth_w = exp(-(rel_d * rel_d));
            let spatial_w = exp(-f32(x * x + y * y) * spatial_k);
            let w = depth_w * spatial_w;
            sum += textureSampleLevel(t_ao, s_linear, suv, 0.0).rg * w;
            wsum += w;
        }
    }
    let out_rg = select(
        textureSampleLevel(t_ao, s_linear, in.uv, 0.0).rg,
        sum / max(wsum, 1e-4),
        wsum > 1e-4
    );
    return vec4<f32>(out_rg, 0.0, 1.0);
}
