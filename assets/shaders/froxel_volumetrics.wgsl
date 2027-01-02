@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var<storage, read> u_lights: array<LocalLight>;
@group(0) @binding(2) var t_depth: texture_depth_2d;
@group(0) @binding(3) var t_csm: texture_depth_2d_array;
@group(0) @binding(4) var s_csm: sampler_comparison;
@group(0) @binding(5) var t_smoke_vol: texture_3d<f32>;
@group(0) @binding(6) var s_linear: sampler;

// Effective phase-g remap. The weather presets store a sharp forward lobe
// (sunset 0.84); scaling it into the 0.5..0.6 band keeps the sunset shafts broad
// and readable instead of collapsing into a hot spot around the sun disc.
// Mirrored by `effective_phase_g` in engine_render/src/volumetrics.rs.
const FOG_PHASE_G_SCALE: f32 = 0.66;
const FOG_PHASE_G_MAX: f32 = 0.62;

// Local-light volumetric halo tuning. Keeps practical streetlamps, vehicle
// headlights, Hongyadong crimson/amber lanterns, and Jiefangbei cyan/magenta
// screens legible as soft anisotropic halos in dusk/night haze without blowout.
const LOCAL_LIGHT_PHASE_BASE: f32 = 0.32;
const LOCAL_LIGHT_PHASE_GAIN: f32 = 0.35;
const LOCAL_LIGHT_PHASE_MAX: f32 = 0.54;
const LOCAL_LIGHT_SCATTER_GAIN: f32 = 0.62;
const LOCAL_LIGHT_INTENSITY_MAX: f32 = 12.0;
const LOCAL_LIGHT_SAMPLE_MAX: f32 = 2.4;
const LOCAL_LIGHT_SCATTER_MAX: f32 = 4.2;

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
    // The per-cascade radii are 9.5/24/50/95 m, so the near cascade only covers a
    // few metres of the march. Sampling the last active cascade keeps the shadow
    // test meaningful out to the tower line, which is where the shafts between
    // buildings come from. One tap either way.
    let ci = u32(clamp(u_frame.csm_params.x, 1.0, 4.0)) - 1u;
    let sc = u_frame.cascade_mats[ci] * vec4<f32>(wp, 1.0);
    let proj = sc.xyz / sc.w;
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, -proj.y * 0.5 + 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }
    return textureSampleCompareLevel(t_csm, s_csm, uv, i32(ci), proj.z - 0.002);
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
    // The march reach comes from the time-of-day fog look (quality-scaled on the
    // CPU), so a low sun can throw shafts across the whole street canyon instead
    // of the old fixed 64 m stub.
    let max_dist = max(u_frame.fog_color.w, 8.0);
    let ray_len = min(length(ray), max_dist);
    let dir = ray / max(length(ray), 0.0001);

    // Time-of-day medium: extinction, height falloff, forward lobe and how hard the
    // sun drives the in-scatter are all uniforms owned by the weather system.
    let fog = u_frame.fog_params;
    let steps = u32(clamp(u_frame.quality1.y, 4.0, 48.0));
    let step_len = ray_len / f32(steps);
    let jitter = hash12(in.clip_pos.xy + vec2<f32>(u_frame.cam_pos.w * 13.7));
    let sun_dir = normalize(u_frame.sun_dir.xyz);
    let phase_g = clamp(fog.z * FOG_PHASE_G_SCALE, 0.0, FOG_PHASE_G_MAX);
    let cos_theta = dot(dir, sun_dir);
    let hg = (1.0 - phase_g * phase_g) / (4.0 * 3.14159 * pow(1.0 + phase_g * phase_g - 2.0 * phase_g * cos_theta, 1.5));

    // Depth-dependent haze: the first metres stay readable, the far end of the
    // march picks up the full density. `fog_shadow.w` is the near-field clarity.
    let near_clear = clamp(u_frame.fog_shadow.w, 0.0, 1.0);
    let depth_far = max(ray_len * 0.7, 1.0);
    // Warm-to-cool shift: looking toward the sun picks up the warm in-scatter,
    // looking away picks up the cool shadow-side tint.
    let toward = clamp(cos_theta * 0.5 + 0.5, 0.0, 1.0);
    let ambient_tint = mix(u_frame.fog_shadow.rgb, u_frame.fog_color.rgb, toward);
    let precip = clamp(u_frame.sky_zenith.w, 0.0, 1.0);
    // Sky pixels end at the far plane, so an unbounded march would stack a full
    // 180 m of fog over the sky dome and wash it flat. The sky already models its
    // own airlight, so only a fraction of the medium applies there.
    let sky_damp = select(1.0, 0.35, depth >= 0.9998);
    // Humid blue-slate far band: far haze desaturates toward cool slate so the
    // skyline separates from the warm near haze, consistent with the P0A grade.
    let far_slate = vec3<f32>(0.28, 0.36, 0.50);

    var scatter = vec3<f32>(0.0);
    var transmittance = 1.0;

    for (var i = 0u; i < steps; i++) {
        let t = (f32(i) + jitter) * step_len;
        let wp = u_frame.cam_pos.xyz + dir * t;

        let depth_gain = mix(1.0 - near_clear, 1.0 + 0.35 * near_clear, smoothstep(0.0, depth_far, t));
        // Sunset haze profile: a ground-hugging layer blended with a broader
        // canyon haze, plus a slow vertical stratification so the air is not one
        // uniform slab. No extra taps; two exps and one sin.
        let h = max(wp.y - 0.5, 0.0);
        let low_haze = exp(-h * fog.y * 1.65);
        let canyon_haze = exp(-h * fog.y * 0.45);
        let strata = 1.0 + 0.12 * sin(h * 0.17 + u_frame.cam_pos.w * 0.05);
        let height_falloff = mix(low_haze, canyon_haze, 0.55) * strata;
        let fog_density = (fog.x + precip * 0.012) * height_falloff * depth_gain * sky_damp;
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
            let far_t = smoothstep(0.30, 1.0, t / max(ray_len, 1.0));
            let sun_in = u_frame.sun_color.rgb * u_frame.sun_dir.w * sun_vis * fog.w * (0.18 + hg * 2.2);
            // Far haze shifts the sun in-scatter slightly blue-slate as well.
            let sun_far = mix(sun_in, sun_in * vec3<f32>(0.80, 0.90, 1.04), far_t * 0.45);
            // Sky ambient split between the warm and the cool end of the look,
            // then pulled toward the humid far band with distance. Kept well below
            // the sun term: the shafts are the contrast between lit and shadowed
            // haze, so too much ambient flattens them away.
            let ambient_far = mix(ambient_tint, far_slate, far_t * 0.55);
            var light_in = sun_far + ambient_far * (0.14 + 0.06 * far_t);

            // Practical lamps, vehicle headlights, lanterns, and neon screens
            // scatter into the haze with a soft anisotropic forward lobe and
            // windowed inverse-square attenuation. White/low-chroma lamps keep
            // a warm pocket tint (`lamp_warm`), while saturated neon (crimson,
            // amber, cyan, magenta) preserves its hue. Contributions are clamped
            // per light and per step so clusters never blow out. Same light
            // loop, no extra taps.
            let n_l = min(u32(clamp(u_frame.quality1.z, 0.0, 8.0)), 8u);
            let local_g = clamp(LOCAL_LIGHT_PHASE_BASE + phase_g * LOCAL_LIGHT_PHASE_GAIN, LOCAL_LIGHT_PHASE_BASE, LOCAL_LIGHT_PHASE_MAX);
            let local_g2 = local_g * local_g;
            var local_scatter = vec3<f32>(0.0);
            for (var li = 0u; li < n_l; li++) {
                let lt = u_lights[li];
                let to_lt = lt.pos_radius.xyz - wp;
                let d = length(to_lt);
                let r = max(lt.pos_radius.w, 0.001);
                if (d < r) {
                    let nd = d / r;
                    let win = clamp(1.0 - nd * nd, 0.0, 1.0);
                    let att = (win * win) / (1.0 + 5.0 * nd * nd);
                    let l_dir = to_lt / max(d, 0.001);
                    let cos_l = dot(dir, l_dir);
                    let denom = max(1.0 + local_g2 - 2.0 * local_g * cos_l, 0.001);
                    let hg_l = (1.0 - local_g2) / (4.0 * 3.14159 * denom * sqrt(denom));
                    let phase_l = mix(0.65, clamp(hg_l * 4.0, 0.15, 3.2), 0.72);
                    let max_c = max(lt.color_int.r, max(lt.color_int.g, lt.color_int.b));
                    let min_c = min(lt.color_int.r, min(lt.color_int.g, lt.color_int.b));
                    let chroma = clamp((max_c - min_c) / max(max_c, 0.001), 0.0, 1.0);
                    let lamp_warm = mix(
                        lt.color_int.rgb * vec3<f32>(1.04, 0.99, 0.92),
                        lt.color_int.rgb,
                        chroma * 0.85,
                    );
                    let intensity = clamp(lt.color_int.w, 0.0, LOCAL_LIGHT_INTENSITY_MAX);
                    let contrib = lamp_warm * intensity * att * phase_l * LOCAL_LIGHT_SCATTER_GAIN * (1.0 - 0.30 * far_t);
                    local_scatter += clamp(contrib, vec3<f32>(0.0), vec3<f32>(LOCAL_LIGHT_SAMPLE_MAX));
                }
            }
            light_in += clamp(local_scatter, vec3<f32>(0.0), vec3<f32>(LOCAL_LIGHT_SCATTER_MAX));

            // Flashlight beam scatters on the dust medium inside the cone.
            if (spot_on && spot_cone > 0.002) {
                light_in += u_frame.spot_color.rgb * u_frame.spot_color.w * spot_cone * 0.16;
            }

            let step_ext = exp(-density * step_len);
            let smoke_albedo = mix(
                vec3<f32>(0.75, 0.80, 0.88),
                vec3<f32>(0.58, 0.53, 0.48),
                clamp(smoke_d, 0.0, 1.0)
            );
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
