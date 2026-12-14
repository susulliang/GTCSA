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
    let n = normalize(cross(dy_p, dx_p));
    let view_vec = normalize(u_frame.cam_pos.xyz - wp);
    let dist_cam = length(u_frame.cam_pos.xyz - wp);

    // 1. Half-res GTAO (6 directions x 3 steps)
    let noise = hash12(in.clip_pos.xy) * 6.283185;
    let world_radius = clamp(0.85 + dist_cam * 0.025, 0.85, 2.2);
    let proj_scale = 1.15 / max(dist_cam, 0.6);
    let uv_radius = clamp(world_radius * proj_scale, 0.008, 0.09);

    var ao_sum = 0.0;
    for (var dir_i = 0u; dir_i < 6u; dir_i++) {
        let ang = noise + f32(dir_i) * (6.283185 / 6.0);
        let dir2 = vec2<f32>(cos(ang), sin(ang));
        var max_h = 0.0;
        for (var s = 1u; s <= 3u; s++) {
            let frac = f32(s) / 3.0;
            let suv = clamp(in.uv + dir2 * (uv_radius * frac), vec2<f32>(0.002), vec2<f32>(0.998));
            let sd = load_depth_uv(suv);
            if (sd < 0.99985) {
                let swp = reconstruct_world(suv, sd);
                let delta = swp - wp;
                let dlen = length(delta);
                if (dlen > 0.02 && dlen < world_radius * 1.4) {
                    let falloff = 1.0 - smoothstep(world_radius * 0.35, world_radius * 1.4, dlen);
                    let h = clamp(dot(delta / dlen, n) - 0.08, 0.0, 1.0) * falloff;
                    max_h = max(max_h, h);
                }
            }
        }
        ao_sum += 1.0 - max_h;
    }
    let ao = clamp(pow(ao_sum / 6.0, 1.35), 0.18, 1.0);

    // 2. Screen-Space Contact Shadows along sun direction (8 steps)
    var contact = 1.0;
    let sun_dir = normalize(u_frame.sun_dir.xyz);
    if (u_frame.sun_dir.w > 0.05 && dot(n, sun_dir) > 0.05) {
        let ray_len = 0.55;
        let jitter = hash12(in.clip_pos.xy + vec2<f32>(19.3, 7.1));
        for (var st = 1u; st <= 8u; st++) {
            let t = ((f32(st) - 0.5 + jitter * 0.4) / 8.0) * ray_len;
            let rwp = wp + sun_dir * t + n * 0.018;
            let clip = u_frame.view_proj * vec4<f32>(rwp, 1.0);
            if (clip.w > 0.001) {
                let ndc = clip.xyz / clip.w;
                let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
                if (suv.x > 0.002 && suv.x < 0.998 && suv.y > 0.002 && suv.y < 0.998 && ndc.z > 0.0 && ndc.z < 1.0) {
                    let sd = load_depth_uv(suv);
                    if (sd < ndc.z - 0.00015) {
                        let swp = reconstruct_world(suv, sd);
                        let thickness = length(swp - rwp);
                        if (thickness < 0.32) {
                            contact = 0.25;
                            break;
                        }
                    }
                }
            }
        }
    }
    let _v = view_vec;
    return vec4<f32>(ao, contact, 0.0, 1.0);
}

@fragment
fn fs_ao_blur(in: VsOut) -> @location(0) vec4<f32> {
    let center_d = load_depth_uv(in.uv);
    let ao_dims = vec2<f32>(textureDimensions(t_ao));
    let texel = 1.0 / ao_dims;

    var sum = vec2<f32>(0.0);
    var wsum = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let suv = clamp(in.uv + vec2<f32>(f32(x), f32(y)) * texel, vec2<f32>(0.001), vec2<f32>(0.999));
            let sd = load_depth_uv(suv);
            let depth_w = exp(-abs(sd - center_d) * 420.0);
            let spatial_w = exp(-f32(x * x + y * y) * 0.22);
            let w = depth_w * spatial_w;
            sum += textureSampleLevel(t_ao, s_linear, suv, 0.0).rg * w;
            wsum += w;
        }
    }
    let out_rg = sum / max(wsum, 0.0001);
    return vec4<f32>(out_rg, 0.0, 1.0);
}
