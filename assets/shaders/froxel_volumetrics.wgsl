@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var<storage, read> u_lights: array<LocalLight>;
@group(0) @binding(2) var t_depth: texture_depth_2d;
@group(0) @binding(3) var t_csm: texture_depth_2d_array;
@group(0) @binding(4) var s_csm: sampler_comparison;
@group(0) @binding(5) var t_smoke_vol: texture_3d<f32>;
@group(0) @binding(6) var s_linear: sampler;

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

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn sample_csm_vol(wp: vec3<f32>) -> f32 {
    let sc = u_frame.cascade_mats[1] * vec4<f32>(wp, 1.0);
    let proj = sc.xyz / sc.w;
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, -proj.y * 0.5 + 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }
    return textureSampleCompareLevel(t_csm, s_csm, uv, 1, proj.z - 0.002);
}

fn sample_smoke(wp: vec3<f32>) -> f32 {
    if (u_frame.smoke_bounds_min.w < 0.5) {
        return 0.0;
    }
    let uvw = (wp - u_frame.smoke_bounds_min.xyz) / u_frame.smoke_bounds_size.xyz;
    if (any(uvw < vec3<f32>(0.0)) || any(uvw > vec3<f32>(1.0))) {
        return 0.0;
    }
    return textureSampleLevel(t_smoke_vol, s_linear, uvw, 0.0).r * u_frame.smoke_bounds_size.w;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = textureDimensions(t_depth);
    let px = clamp(vec2<i32>(in.uv * vec2<f32>(dims)), vec2<i32>(0), vec2<i32>(dims) - 1);
    let depth = textureLoad(t_depth, px, 0);

    let ndc = vec2<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let far_w = u_frame.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
    let end_pos = far_w.xyz / far_w.w;
    let ray = end_pos - u_frame.cam_pos.xyz;
    let ray_len = min(length(ray), 64.0);
    let dir = ray / max(length(ray), 0.0001);

    let steps = 32u;
    let step_len = ray_len / f32(steps);
    let jitter = hash12(in.clip_pos.xy + vec2<f32>(u_frame.cam_pos.w * 13.7));
    let sun_dir = normalize(u_frame.sun_dir.xyz);
    let phase_g = 0.66;
    let cos_theta = dot(dir, sun_dir);
    let hg = (1.0 - phase_g * phase_g) / (4.0 * 3.14159 * pow(1.0 + phase_g * phase_g - 2.0 * phase_g * cos_theta, 1.5));

    var scatter = vec3<f32>(0.0);
    var transmittance = 1.0;

    for (var i = 0u; i < steps; i++) {
        let t = (f32(i) + jitter) * step_len;
        let wp = u_frame.cam_pos.xyz + dir * t;

        let height_falloff = exp(-max(wp.y - 0.5, 0.0) * 0.055);
        let fog_density = (0.0048 + u_frame.sky_zenith.w * 0.012) * height_falloff;
        let smoke_d = sample_smoke(wp);

        // Tactical flashlight cone: adds a participating dust medium inside the beam
        // so dark MTR tunnels show a visible light shaft even with no smoke grenade.
        let spot_on = u_frame.spot_color.w > 0.001;
        var spot_cone = 0.0;
        if (spot_on) {
            let t_f = wp - u_frame.spot_pos.xyz;
            let d_s = length(t_f);
            if (d_s < u_frame.spot_pos.w) {
                let cd = dot(t_f / max(d_s, 0.001), normalize(u_frame.spot_dir.xyz));
                let cone = smoothstep(u_frame.spot_dir.w, u_frame.spot_dir.w + 0.06, cd);
                spot_cone = cone * pow(1.0 - d_s / u_frame.spot_pos.w, 1.5);
            }
        }
        let density = fog_density + smoke_d * 0.48 + spot_cone * 0.024;

        if (density > 0.0005) {
            let sun_vis = sample_csm_vol(wp);
            var light_in = u_frame.sun_color.rgb * u_frame.sun_dir.w * sun_vis * (0.22 + hg * 2.2);
            light_in += u_frame.sky_horizon.rgb * 0.42;

            // Muzzle flashes & explosions illuminate volumetric smoke
            let n_l = min(u_frame.probe_grid_dims.w, 8u);
            for (var li = 0u; li < n_l; li++) {
                let lt = u_lights[li];
                let d = length(lt.pos_radius.xyz - wp);
                if (d < lt.pos_radius.w) {
                    let att = pow(1.0 - d / lt.pos_radius.w, 2.0);
                    light_in += lt.color_int.rgb * lt.color_int.w * att * 0.35;
                }
            }

            // Flashlight beam scatters on the dust medium inside the cone.
            if (spot_on && spot_cone > 0.002) {
                light_in += u_frame.spot_color.rgb * u_frame.spot_color.w * spot_cone * 0.16;
            }

            let step_ext = exp(-density * step_len);
            let smoke_albedo = mix(vec3<f32>(0.75, 0.80, 0.88), vec3<f32>(0.68, 0.72, 0.76), clamp(smoke_d, 0.0, 1.0));
            scatter += transmittance * light_in * smoke_albedo * (1.0 - step_ext);
            transmittance *= step_ext;
            if (transmittance < 0.02) {
                break;
            }
        }
    }

    // Alpha stores (1 - transmittance) for clean compositing over HDR scene
    return vec4<f32>(scatter, 1.0 - transmittance);
}
