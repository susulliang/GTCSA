@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var t_hdr: texture_2d<f32>;
@group(0) @binding(2) var t_vol: texture_2d<f32>;
@group(0) @binding(3) var t_bloom: texture_2d<f32>;
@group(0) @binding(4) var t_ao: texture_2d<f32>;
@group(0) @binding(5) var t_depth: texture_depth_2d;
@group(0) @binding(6) var s_linear: sampler;
@group(0) @binding(7) var t_streak: texture_2d<f32>;
@group(0) @binding(8) var t_shafts: texture_2d<f32>;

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

// ACES fit with the white point normalized by the curve's asymptote (a / c)
// so the shoulder approaches 1.0 smoothly instead of hard-clipping around HDR
// ~7.2. The input gain keeps mid-tones calibrated to the previous fit while
// giving HDR values up to ~16 a clean roll-off (HDR 16 -> ~0.987 linear).
const TONEMAP_GAIN: f32 = 1.13;
const ACES_A: f32 = 2.51;
const ACES_B: f32 = 0.03;
const ACES_C: f32 = 2.43;
const ACES_D: f32 = 0.59;
const ACES_E: f32 = 0.14;

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let v = max(x, vec3<f32>(0.0));
    let n = v * (ACES_A * v + ACES_B);
    let d = v * (ACES_C * v + ACES_D) + ACES_E;
    return (n / d) * (ACES_C / ACES_A);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

/// ACES base curve (asymptote-normalized, no hard clip) + a gentle S-curve for
/// mid-tone punch, then a hue-preserving highlight rolloff so saturated neon
/// does not clip to flat white.
fn tonemap(x: vec3<f32>) -> vec3<f32> {
    let t = aces_filmic(max(x, vec3<f32>(0.0)) * TONEMAP_GAIN);
    let s = smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), t);
    var c = mix(t, s, 0.10);
    let l = luma(c);
    let hi = smoothstep(0.55, 1.0, l) * 0.22;
    c = mix(c, vec3<f32>(l), hi);
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

/// Stage 1: HDR scene + volumetrics + bloom + anamorphic streak + GTAO/contact
/// shadows, tonemapped once into a display-referred LDR buffer.
@fragment
fn fs_composite(in: VsOut) -> @location(0) vec4<f32> {
    let suv = clamp(in.uv, vec2<f32>(0.001), vec2<f32>(0.999));
    var hdr = textureSampleLevel(t_hdr, s_linear, suv, 0.0).rgb;

    // Diagnostic views (workstream I) show the raw shading input: no AO, bloom,
    // volumetrics, streak, night-ops overlay or tonemap. Only the fixed exposure
    // and the display gamma are applied so values stay comparable between captures.
    if (u_frame.debug_params.x > 0.5) {
        let dbg = hdr * clamp(u_frame.sky_horizon.w, 0.05, 8.0);
        return vec4<f32>(pow(clamp(dbg, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2)), 1.0);
    }

    // AO / contact shadows only touch opaque scene geometry (never the sky).
    let depth_dims = textureDimensions(t_depth);
    let px = clamp(vec2<i32>(suv * vec2<f32>(depth_dims)), vec2<i32>(0), vec2<i32>(depth_dims) - 1);
    let d = textureLoad(t_depth, px, 0);
    if (d < 0.99985) {
        let ao_contact = textureSampleLevel(t_ao, s_linear, suv, 0.0).rg;
        hdr *= mix(1.0, ao_contact.r, 0.84) * mix(1.0, ao_contact.g, 0.62);
    }

    let bloom = textureSampleLevel(t_bloom, s_linear, suv, 0.0).rgb;
    let vol = textureSampleLevel(t_vol, s_linear, suv, 0.0);
    // The bloom weight is part of the time-of-day grade preset (a little stronger
    // at sunset so the low sun and the neon read as one glow).
    var col = (hdr + bloom * 0.52 * max(u_frame.grade_shadows.w, 0.0)) * (1.0 - vol.a) + vol.rgb;

    // Anamorphic neon streak: cool-tinted, energy-limited horizontal smear.
    let streak = min(textureSampleLevel(t_streak, s_linear, suv, 0.0).rgb, vec3<f32>(3.0));
    col += streak * vec3<f32>(0.55, 0.72, 1.25) * clamp(u_frame.post_params.x, 0.0, 1.0);

    // Sun shafts: the quarter-res depth march already carries the time-of-day
    // colour and the occlusion mask, so this is one filtered fetch.
    let shafts = textureSampleLevel(t_shafts, s_linear, suv, 0.0);
    col += shafts.rgb;

    // Eye adaptation. Clamped so a capture-time exposure lock, a bad dt or a NaN
    // cannot drive the whole frame to black or white.
    col *= clamp(u_frame.sky_horizon.w, 0.05, 8.0);

    var ldr = tonemap(col);

    // Cheap screen-space sun flare: two analytic ghosts on the sun -> centre axis.
    // No texture taps (a few ALU), skipped when the preset disables the sun (night)
    // or when the sun is behind the camera. The night-ops views below overwrite
    // `ldr` entirely, so the flare never leaks into NVG/thermal.
    let flare_gain = clamp(u_frame.grade_highlights.w, 0.0, 1.0)
        * clamp(u_frame.sun_dir.w, 0.0, 4.0) * 0.028;
    if (flare_gain > 0.001 && u_frame.post_params.w < 0.5) {
        let far_pt = u_frame.cam_pos.xyz + normalize(u_frame.sun_dir.xyz) * 12000.0;
        let sun_clip = u_frame.view_proj * vec4<f32>(far_pt, 1.0);
        if (sun_clip.w > 0.0) {
            let sun_uv = vec2<f32>(0.5 * sun_clip.x / sun_clip.w + 0.5, 0.5 - 0.5 * sun_clip.y / sun_clip.w);
            // Ghosts only make sense when the source is actually in frame: a sun
            // just outside the view would otherwise park a blob on the edge.
            if (all(sun_uv > vec2<f32>(0.0)) && all(sun_uv < vec2<f32>(1.0))) {
                let axis = vec2<f32>(0.5) - sun_uv;
                let g1 = sun_uv + axis * 0.72;
                let g2 = sun_uv + axis * 1.35;
                let d1 = length((in.uv - g1) * vec2<f32>(1.0, 0.72));
                let d2 = length((in.uv - g2) * vec2<f32>(1.0, 0.72));
                let ghost = exp(-d1 * d1 * 220.0) * 0.40 + exp(-d2 * d2 * 520.0) * 0.22;
                let ghost_tint = mix(
                    vec3<f32>(0.45, 0.70, 1.15),
                    vec3<f32>(1.15, 0.72, 0.38),
                    smoothstep(0.0, 0.6, length(axis))
                );
                ldr += ghost_tint * ghost * flare_gain;
            }
        }
    }

    // Flashbang whiteout (applied in display space so it saturates cleanly)
    ldr = mix(ldr, vec3<f32>(1.0), clamp(u_frame.flash_params.x, 0.0, 1.0));

    // ---- Night-ops display overlays (display-referred approximations) --------
    // post_params.w: 0 = normal, 1 = NVG, 2 = thermal. Applied after ACES so the
    // phosphor / heat ramp maps a stable display-referred image. There is no second
    // scene pass and no G-buffer, so thermal is a luminance ramp rather than a real
    // emissivity simulation.
    let view_mode = u_frame.post_params.w;
    if (view_mode > 0.5 && view_mode < 1.5) {
        let l = luma(ldr);
        let gain = 1.0 + 2.4 * smoothstep(0.02, 0.6, l);
        var nvg = vec3<f32>(0.025, 0.10, 0.035) + vec3<f32>(0.16, 1.0, 0.24) * pow(l, 0.72) * gain;
        let t = u_frame.cam_pos.w;
        let n = hash12(in.uv * vec2<f32>(640.0, 360.0) + vec2<f32>(t * 57.0, t * 23.0));
        nvg += (n - 0.5) * 0.07;
        nvg *= 1.0 - 0.09 * sin(in.uv.y * 900.0);
        let vd = length(in.uv - vec2<f32>(0.5));
        nvg *= 1.0 - smoothstep(0.30, 0.80, vd) * 0.55;
        ldr = clamp(nvg, vec3<f32>(0.0), vec3<f32>(1.0));
    } else if (view_mode > 1.5) {
        let l = clamp(luma(ldr) * 1.45, 0.0, 1.0);
        var th = vec3<f32>(0.02, 0.0, 0.07);
        th = mix(th, vec3<f32>(0.32, 0.02, 0.34), smoothstep(0.08, 0.34, l));
        th = mix(th, vec3<f32>(0.82, 0.08, 0.12), smoothstep(0.30, 0.55, l));
        th = mix(th, vec3<f32>(1.0, 0.52, 0.05), smoothstep(0.50, 0.76, l));
        th = mix(th, vec3<f32>(1.0, 0.96, 0.78), smoothstep(0.74, 0.98, l));
        ldr = th;
    }
    return vec4<f32>(pow(max(ldr, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)), 1.0);
}
