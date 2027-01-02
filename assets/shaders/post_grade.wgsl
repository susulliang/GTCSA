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

// C1-continuous highlight shoulder: identity below the knee, then an
// exponential roll-off that approaches 1.0 asymptotically, so grade contrast
// and tint gains can never hard-clip a channel.
fn soft_shoulder(c: vec3<f32>) -> vec3<f32> {
    let knee = 0.82;
    let span = 1.0 - knee;
    let x = max(c, vec3<f32>(0.0));
    let over = max(x - vec3<f32>(knee), vec3<f32>(0.0));
    let rolled = vec3<f32>(knee) + vec3<f32>(span) * (vec3<f32>(1.0) - exp(-over / span));
    return select(x, rolled, x > vec3<f32>(knee));
}

@fragment
fn fs_grade(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(t_ldr));
    let texel = 1.0 / dims;
    var rgb = fetch(in.uv);

    // --- FXAA 3.11 Quality (9-tap neighborhood + subpixel AA + 4-step edge search) ---
    if (u_frame.flash_params.w > 0.5) {
        let rgb_n  = fetch(in.uv + vec2<f32>( 0.0, -1.0) * texel);
        let rgb_s  = fetch(in.uv + vec2<f32>( 0.0,  1.0) * texel);
        let rgb_w  = fetch(in.uv + vec2<f32>(-1.0,  0.0) * texel);
        let rgb_e  = fetch(in.uv + vec2<f32>( 1.0,  0.0) * texel);
        let rgb_nw = fetch(in.uv + vec2<f32>(-1.0, -1.0) * texel);
        let rgb_ne = fetch(in.uv + vec2<f32>( 1.0, -1.0) * texel);
        let rgb_sw = fetch(in.uv + vec2<f32>(-1.0,  1.0) * texel);
        let rgb_se = fetch(in.uv + vec2<f32>( 1.0,  1.0) * texel);

        let l_m  = luma(rgb);
        let l_n  = luma(rgb_n);
        let l_s  = luma(rgb_s);
        let l_w  = luma(rgb_w);
        let l_e  = luma(rgb_e);
        let l_nw = luma(rgb_nw);
        let l_ne = luma(rgb_ne);
        let l_sw = luma(rgb_sw);
        let l_se = luma(rgb_se);

        let l_min = min(l_m, min(min(l_n, l_s), min(l_w, l_e)));
        let l_max = max(l_m, max(max(l_n, l_s), max(l_w, l_e)));
        let contrast = l_max - l_min;

        if (contrast >= max(0.0312, l_max * 0.125)) {
            let l_ns = l_n + l_s;
            let l_we = l_w + l_e;
            let subpix_l = (2.0 * (l_ns + l_we) + (l_nw + l_ne + l_sw + l_se)) * (1.0 / 12.0);
            let subpix_r = clamp(abs(subpix_l - l_m) / max(contrast, 1e-4), 0.0, 1.0);
            let subpix_f = (-2.0 * subpix_r + 3.0) * subpix_r * subpix_r;
            let subpix_blend = subpix_f * subpix_f * 0.75;

            let edge_h = abs(-2.0 * l_w + l_nw + l_sw)
                       + abs(-2.0 * l_m + l_n + l_s) * 2.0
                       + abs(-2.0 * l_e + l_ne + l_se);
            let edge_v = abs(-2.0 * l_n + l_nw + l_ne)
                       + abs(-2.0 * l_m + l_w + l_e) * 2.0
                       + abs(-2.0 * l_s + l_sw + l_se);
            let is_horz = edge_h >= edge_v;

            let step_len = select(texel.x, texel.y, is_horz);
            let l_1 = select(l_w, l_n, is_horz);
            let l_2 = select(l_e, l_s, is_horz);
            let g_1 = abs(l_1 - l_m);
            let g_2 = abs(l_2 - l_m);
            let is_1 = g_1 >= g_2;
            let grad_scaled = 0.25 * max(g_1, g_2);

            let dir_sign = select(1.0, -1.0, is_1);
            let l_local_avg = 0.5 * (select(l_2, l_1, is_1) + l_m);

            var uv_b = in.uv;
            if (is_horz) {
                uv_b.y += dir_sign * step_len * 0.5;
            } else {
                uv_b.x += dir_sign * step_len * 0.5;
            }

            let off = select(vec2<f32>(0.0, texel.y), vec2<f32>(texel.x, 0.0), is_horz);
            var uv1 = uv_b - off;
            var uv2 = uv_b + off;
            var l_end1 = luma(fetch(uv1)) - l_local_avg;
            var l_end2 = luma(fetch(uv2)) - l_local_avg;
            var done1 = abs(l_end1) >= grad_scaled;
            var done2 = abs(l_end2) >= grad_scaled;

            let steps = array<f32, 4>(1.5, 2.0, 2.5, 4.0);
            for (var i = 0; i < 4; i++) {
                if (done1 && done2) { break; }
                if (!done1) {
                    uv1 -= off * steps[i];
                    l_end1 = luma(fetch(uv1)) - l_local_avg;
                    done1 = abs(l_end1) >= grad_scaled;
                }
                if (!done2) {
                    uv2 += off * steps[i];
                    l_end2 = luma(fetch(uv2)) - l_local_avg;
                    done2 = abs(l_end2) >= grad_scaled;
                }
            }

            let dist1 = select(uv_b.y - uv1.y, uv_b.x - uv1.x, is_horz);
            let dist2 = select(uv2.y - uv_b.y, uv2.x - uv_b.x, is_horz);
            let is_d1 = dist1 < dist2;
            let dist_min = min(dist1, dist2);
            let span = max(dist1 + dist2, 1e-4);
            let pixel_off = -dist_min / span + 0.5;
            let l_m_lt_avg = (l_m - l_local_avg) < 0.0;
            let correct_var = ((select(l_end2, l_end1, is_d1) < 0.0) != l_m_lt_avg);
            let edge_blend = select(0.0, pixel_off, correct_var);
            let final_blend = max(edge_blend, subpix_blend);

            var final_uv = in.uv;
            if (is_horz) {
                final_uv.y += dir_sign * final_blend * step_len;
            } else {
                final_uv.x += dir_sign * final_blend * step_len;
            }
            rgb = fetch(final_uv);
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
    // `grade_params.x` and stays at the pinned 0.94 desaturation value (v0.2.21).
    if (u_frame.post_params.z > 0.5 && u_frame.post_params.w < 0.5 && u_frame.debug_params.w > 0.5) {
        let l = luma(rgb);
        // Ambient cool/warm split kept subtle so the time-of-day preset owns
        // the palette instead of double-tinting shadows purple.
        let tint = mix(
            vec3<f32>(0.93, 0.99, 1.08),
            vec3<f32>(1.07, 1.01, 0.93),
            smoothstep(0.10, 0.85, l)
        );
        rgb *= mix(vec3<f32>(1.0), tint, 0.32);

        // Preset split toning: cool shadow end, warm highlight end. The weights are
        // luminance-only so saturated neon keeps its hue while the ramp is tinted.
        let split = clamp(u_frame.grade_params.z, 0.0, 1.0);
        let shadow_w = (1.0 - smoothstep(0.02, 0.42, l)) * split;
        let highlight_w = smoothstep(0.45, 0.95, l) * split;
        rgb *= mix(vec3<f32>(1.0), u_frame.grade_shadows.rgb, shadow_w);
        rgb *= mix(vec3<f32>(1.0), u_frame.grade_highlights.rgb, highlight_w);

        rgb = mix(vec3<f32>(luma(rgb)), rgb, clamp(u_frame.grade_params.x, 0.0, 1.0));

        // Contrast as a smoothstep S-curve blend: adds punch in the mids and
        // highlights without the hard 0.5-pivot crush on the darks, so the
        // foreground stays readable at sunset.
        let contrast = max(u_frame.grade_params.y, 0.0);
        let s_curve = smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), rgb);
        let punch = clamp((contrast - 1.0) * 1.8, 0.0, 0.85);
        rgb = mix(rgb, s_curve, punch);

        // Fine black toe deepens the shadow floor slightly, then a fixed gentle
        // S-curve; the soft shoulder rolls off highlights instead of clipping.
        let toe = clamp(u_frame.grade_params.w, 0.0, 0.1);
        rgb = mix(rgb, smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), rgb), toe * 8.0);
        rgb = mix(rgb, smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), rgb), 0.03);
        rgb = soft_shoulder(rgb);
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
