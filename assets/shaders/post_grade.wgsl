@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var t_ldr: texture_2d<f32>;
@group(0) @binding(2) var s_linear: sampler;

// Stage 2 (swapchain resolution): FXAA -> RCAS -> colour grade -> grain/dither.
// The previous single-pass version re-sampled HDR, bloom, AO and volumetrics for
// every FXAA/RCAS tap (up to 13x per pixel); this pass only touches the LDR image.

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

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn fetch(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(t_ldr, s_linear, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
}

@fragment
fn fs_grade(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(t_ldr));
    let texel = 1.0 / dims;
    var rgb = fetch(in.uv);

    // --- FXAA (luma edge resolve, 5 taps) -----------------------------------
    if (u_frame.flash_params.w > 0.5) {
        let rgb_nw = fetch(in.uv + vec2<f32>(-1.0, -1.0) * texel);
        let rgb_ne = fetch(in.uv + vec2<f32>( 1.0, -1.0) * texel);
        let rgb_sw = fetch(in.uv + vec2<f32>(-1.0,  1.0) * texel);
        let rgb_se = fetch(in.uv + vec2<f32>( 1.0,  1.0) * texel);

        let l_nw = luma(rgb_nw);
        let l_ne = luma(rgb_ne);
        let l_sw = luma(rgb_sw);
        let l_se = luma(rgb_se);
        let l_m = luma(rgb);

        let l_min = min(l_m, min(min(l_nw, l_ne), min(l_sw, l_se)));
        let l_max = max(l_m, max(max(l_nw, l_ne), max(l_sw, l_se)));
        let contrast = l_max - l_min;

        if (contrast > max(0.04, l_max * 0.125)) {
            var dir = vec2<f32>(
                -((l_nw + l_ne) - (l_sw + l_se)),
                ((l_nw + l_sw) - (l_ne + l_se))
            );
            let dir_reduce = max((l_nw + l_ne + l_sw + l_se) * 0.03125, 0.0078125);
            let rcp_min = 1.0 / (min(abs(dir.x), abs(dir.y)) + dir_reduce);
            dir = clamp(dir * rcp_min, vec2<f32>(-8.0), vec2<f32>(8.0)) * texel;

            let a = 0.5 * (fetch(in.uv + dir * (1.0 / 3.0 - 0.5)) + fetch(in.uv + dir * (2.0 / 3.0 - 0.5)));
            let b = a * 0.5 + 0.25 * (fetch(in.uv + dir * -0.5) + fetch(in.uv + dir * 0.5));
            let lb = luma(b);
            rgb = select(b, a, lb < l_min || lb > l_max);
        }
    }

    // --- RCAS-style contrast-adaptive sharpening (preset gated) --------------
    if (u_frame.quality1.w > 0.5) {
        let n = fetch(in.uv + vec2<f32>( 0.0, -1.0) * texel);
        let s = fetch(in.uv + vec2<f32>( 0.0,  1.0) * texel);
        let w = fetch(in.uv + vec2<f32>(-1.0,  0.0) * texel);
        let e = fetch(in.uv + vec2<f32>( 1.0,  0.0) * texel);
        let mn = min(rgb, min(min(n, s), min(w, e)));
        let mx = max(rgb, max(max(n, s), max(w, e)));
        let amp = clamp(min(mn, 1.0 - mx) / max(mx, vec3<f32>(0.001)), vec3<f32>(0.0), vec3<f32>(1.0));
        let sharp_w = -0.14 * amp;
        rgb = clamp((rgb + (n + s + w + e) * sharp_w) / (1.0 + 4.0 * sharp_w), mn, mx);
    }

    // --- Cinematic grade (time-of-day preset: split toning + contrast) -------
    // District grading is deliberately not applied to night-ops optics
    // (`post_params.w` != 0) or to scenes the caller marks as non-HK
    // (`debug_params.w` = 0); HUD glyphs are drawn after this pass and never graded.
    // The preset only owns contrast, split toning and the black lift: saturation is
    // `grade_params.x` and stays at the shipped 0.90 desaturation value.
    if (u_frame.post_params.z > 0.5 && u_frame.post_params.w < 0.5 && u_frame.debug_params.w > 0.5) {
        let l = luma(rgb);
        let tint = mix(
            vec3<f32>(0.93, 0.99, 1.08),
            vec3<f32>(1.07, 1.01, 0.93),
            smoothstep(0.10, 0.85, l)
        );
        rgb *= mix(vec3<f32>(1.0), tint, 0.60);

        // Preset split toning: cool shadow end, warm highlight end. The weights are
        // luminance-only so saturated neon keeps its hue while the ramp is tinted.
        let split = clamp(u_frame.grade_params.z, 0.0, 1.0);
        let shadow_w = (1.0 - smoothstep(0.05, 0.50, l)) * split;
        let highlight_w = smoothstep(0.50, 1.0, l) * split;
        rgb *= mix(vec3<f32>(1.0), u_frame.grade_shadows.rgb, shadow_w);
        rgb *= mix(vec3<f32>(1.0), u_frame.grade_highlights.rgb, highlight_w);

        rgb = mix(vec3<f32>(luma(rgb)), rgb, clamp(u_frame.grade_params.x, 0.0, 1.0));

        // Controlled contrast about the 0.5 pivot, then a black lift so the tower
        // silhouettes stay readable instead of crushing to pure black.
        rgb = clamp((rgb - vec3<f32>(0.5)) * u_frame.grade_params.y + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));
        let toe = clamp(u_frame.grade_params.w, 0.0, 0.1);
        rgb = mix(rgb, smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), rgb), toe * 8.0);
        rgb = mix(rgb, smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), rgb), 0.04);
        let d_center = length(in.uv - vec2<f32>(0.5));
        rgb *= 1.0 - smoothstep(0.45, 0.95, d_center) * 0.14;
    }

    // --- Feedback vignettes (damage / bullet-time focus) --------------------
    let d_center = length(in.uv - vec2<f32>(0.5));
    let vig = smoothstep(0.25, 0.78, d_center) * clamp(u_frame.flash_params.y, 0.0, 1.0);
    rgb = mix(rgb, vec3<f32>(0.85, 0.05, 0.05), vig * 0.65);
    let bt = clamp(u_frame.player_foot_r.w, 0.0, 1.0);
    rgb *= 1.0 - smoothstep(0.32, 0.88, d_center) * bt * 0.28;

    // --- Film grain + ordered output dither ---------------------------------
    let t = u_frame.cam_pos.w;
    let grain = hash12(in.uv * dims + vec2<f32>(t * 61.7, t * 37.3)) - 0.5;
    rgb += grain * clamp(u_frame.post_params.y, 0.0, 0.1) * (1.0 - 0.6 * luma(rgb));
    rgb += (hash12(in.uv * dims + vec2<f32>(0.37, 0.71)) - 0.5) / 255.0;

    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
