@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var t_hdr: texture_2d<f32>;
@group(0) @binding(2) var t_vol: texture_2d<f32>;
@group(0) @binding(3) var t_bloom: texture_2d<f32>;
@group(0) @binding(4) var t_ao: texture_2d<f32>;
@group(0) @binding(5) var t_depth: texture_depth_2d;
@group(0) @binding(6) var s_linear: sampler;
@group(0) @binding(7) var t_streak: texture_2d<f32>;
@group(0) @binding(8) var t_shafts: texture_2d<f32>;
@group(0) @binding(9) var t_bloom_wide: texture_2d<f32>;
@group(0) @binding(10) var t_exposure: texture_2d<f32>;
@group(0) @binding(11) var<uniform> u_post: PostParams;

// Must match `PostParams` in crates/engine_render/src/post.rs (64 bytes).
struct PostParams {
    // x = lut_strength (0..1), y = lut_index, z = lut_rows, w = lut_size
    params0: vec4<f32>,
    // x = auto_exposure, y = exposure_bias, z = halation, w = lens_dirt
    params1: vec4<f32>,
    // x = chromatic_aberration, y = bloom_physical, z = grain_seed, w = vignette
    params2: vec4<f32>,
    params3: vec4<f32>,
};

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

// Filmic tonemap — v0.3.1 WS-P3D AgX-style hue-preserving shoulder.
//
// Calibration (kept from W1): neutral HDR 1.0 -> 0.8126 linear (~0.8 linear,
// 0.91 display after gamma), HDR 16 -> ~0.99 linear, no hard clip.
//
// Curve:
//   1. Luminance `l = luma(x)` goes through the asymptote-normalised ACES
//      filmic curve (same fit + gain as W1), then a 10 % smoothstep S-curve
//      for mid-tone punch: `lt`.
//   2. Hue-preserving scaling: the chroma `x - l` is scaled by `lt / l`, so
//      colour ratios (hue) are preserved instead of per-channel clipping.
//   3. AgX-style inset: as `lt` rises into the shoulder the chroma is pulled
//      toward neutral (`inset` 0.22 -> 0.77), desaturating highlights smoothly.
//   4. Per-channel asymptotic soft shoulder (knee 0.86 -> 1.0) guarantees the
//      output never exceeds 1.0; saturated highlights roll toward white.
const TONEMAP_GAIN: f32 = 1.13;
const ACES_A: f32 = 2.51;
const ACES_B: f32 = 0.03;
const ACES_C: f32 = 2.43;
const ACES_D: f32 = 0.59;
const ACES_E: f32 = 0.14;

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

/// Scalar asymptote-normalised ACES filmic curve.
fn filmic_curve(x: f32) -> f32 {
    let v = max(x, 0.0) * TONEMAP_GAIN;
    let n = v * (ACES_A * v + ACES_B);
    let d = v * (ACES_C * v + ACES_D) + ACES_E;
    return (n / d) * (ACES_C / ACES_A);
}

fn soft_clip(c: vec3<f32>) -> vec3<f32> {
    let knee = 0.86;
    let span = 1.0 - knee;
    let over = max(c - vec3<f32>(knee), vec3<f32>(0.0));
    let rolled = vec3<f32>(knee) + vec3<f32>(span) * (vec3<f32>(1.0) - exp(-over / span));
    return select(c, rolled, c > vec3<f32>(knee));
}

fn tonemap(x: vec3<f32>) -> vec3<f32> {
    let v = max(x, vec3<f32>(0.0));
    let l = luma(v);
    let lt = filmic_curve(l);
    let s = smoothstep(0.0, 1.0, lt);
    let lt2 = mix(lt, s, 0.10);
    // Hue-preserving chroma scale, then AgX-style highlight inset.
    let chroma = v - vec3<f32>(l);
    let inset = 0.22 + 0.55 * smoothstep(0.55, 1.0, lt2);
    let scale = lt2 / max(l, 1e-4);
    var c = vec3<f32>(lt2) + chroma * scale * (1.0 - inset);
    c = soft_clip(c);
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Procedural lens dirt: low-frequency value-noise blobs biased toward the
// frame edges, masked by bloom in the composite. Deterministic, no texture.
fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash12(i);
    let b = hash12(i + vec2<f32>(1.0, 0.0));
    let c = hash12(i + vec2<f32>(0.0, 1.0));
    let d = hash12(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn lens_dirt_pattern(uv: vec2<f32>) -> f32 {
    let p = uv * vec2<f32>(1.78, 1.0) * 3.2;
    let n = value_noise(p) * 0.55
        + value_noise(p * 2.1 + vec2<f32>(7.3, 1.7)) * 0.30
        + value_noise(p * 4.7 + vec2<f32>(13.1, 5.9)) * 0.15;
    let spots = smoothstep(0.50, 0.80, n);
    let edge = smoothstep(0.12, 0.75, length(uv - vec2<f32>(0.5)));
    return spots * (0.35 + 0.65 * edge);
}

/// Stage 1: HDR scene + volumetrics + bloom + halation + lens dirt + streak +
/// GTAO/contact shadows, exposure, tonemap into a display-referred LDR buffer.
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
    let bloom_wide = textureSampleLevel(t_bloom_wide, s_linear, suv, 0.0).rgb;
    let vol = textureSampleLevel(t_vol, s_linear, suv, 0.0);
    // The bloom weight is part of the time-of-day grade preset (a little stronger
    // at sunset so the low sun and the neon read as one glow).
    let bloom_gain = max(u_frame.grade_shadows.w, 0.0);
    var bloom_term = bloom * 0.52 * bloom_gain;
    if (u_post.params2.y > 0.5) {
        // Physical energy-conserving composite: normalise by the bloom energy so
        // a very hot frame does not blow out as the glow accumulates.
        let e = luma(bloom);
        bloom_term = bloom * 0.44 * bloom_gain / (1.0 + e * 0.30);
    }
    var col = (hdr + bloom_term) * (1.0 - vol.a) + vol.rgb;

    // Halation: red-orange fringe from the wider bloom mip, low strength.
    let halation = clamp(u_post.params1.z, 0.0, 2.0);
    if (halation > 0.001) {
        let warm = vec3<f32>(1.0, 0.30, 0.09);
        let lw = luma(bloom_wide);
        let mask = 0.35 + 0.65 * smoothstep(0.05, 0.90, lw);
        col += bloom_wide * warm * halation * 0.28 * mask;
    }

    // Lens dirt: procedural dust pattern masked by the wide bloom.
    let dirt_amt = clamp(u_post.params1.w, 0.0, 1.0);
    if (dirt_amt > 0.001) {
        // v0.3.1 hotfix: 0.85 added a heavy haze veil over bright night scenes.
        col += bloom_wide * lens_dirt_pattern(suv) * dirt_amt * 0.30;
    }

    // Anamorphic neon streak: cool-tinted, energy-limited horizontal smear.
    let streak = min(textureSampleLevel(t_streak, s_linear, suv, 0.0).rgb, vec3<f32>(3.0));
    col += streak * vec3<f32>(0.55, 0.72, 1.25) * clamp(u_frame.post_params.x, 0.0, 1.0);

    // Sun shafts: the quarter-res depth march already carries the time-of-day
    // colour and the occlusion mask, so this is one filtered fetch.
    let shafts = textureSampleLevel(t_shafts, s_linear, suv, 0.0);
    col += shafts.rgb;

    // Eye adaptation: GPU auto-exposure target when enabled, otherwise the CPU
    // iris value in `sky_horizon.w`. Clamped so a capture-time exposure lock, a
    // bad dt or a NaN cannot drive the whole frame to black or white.
    let gpu_exposure = textureLoad(t_exposure, vec2<i32>(0, 0), 0).r;
    let exposure = select(u_frame.sky_horizon.w, gpu_exposure, u_post.params1.x > 0.5);
    col *= clamp(exposure, 0.05, 8.0);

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
    // post_params.w: 0 = normal, 1 = NVG, 2 = thermal. Applied after the tonemap
    // so the phosphor / heat ramp maps a stable display-referred image. There is
    // no second scene pass and no G-buffer, so thermal is a luminance ramp rather
    // than a real emissivity simulation.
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
