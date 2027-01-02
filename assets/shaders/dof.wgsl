// v0.3.1 WS-P3D: depth of field (half-res CoC + golden-angle bokeh gather).
//
// Three half/full-res passes plus a copy entry point, all standalone:
//   fs_coc       full-res depth -> half-res CoC   (r = signed coc -1..1, g = linear depth)
//   fs_gather    full-res HDR  -> half-res bokeh  (rgb = gathered colour, a = |coc|)
//   fs_composite full-res HDR + half-res bokeh -> full-res output
//   fs_blit      full-res copy (used by `DofPass::blit_to` to write in place)
//
// CoC model: a thin-lens-inspired defocus magnitude
//   coc = 1 - exp(-max(|d - focus| - range, 0) * aperture * K / max(d, 1))
// signed negative in front of the focus band and positive behind it, scaled by
// `max_coc` pixels. Far field saturates smoothly (no blow-up at infinity) and
// the focus band is exactly sharp.
//
// Shared bind group layout (one layout for every entry point):
//   @binding(0) DofUniforms
//   @binding(1) t_color   full-res HDR (fs_gather / fs_composite / fs_blit)
//   @binding(2) t_depth   scene depth (fs_coc)
//   @binding(3) t_coc     half-res CoC (fs_gather / fs_composite)
//   @binding(4) t_gather  half-res bokeh (fs_composite)
//   @binding(5) s_linear  clamp-to-edge linear sampler

struct DofUniforms {
    inv_view_proj: mat4x4<f32>,
    // x = full width, y = full height, z = near, w = far
    params0: vec4<f32>,
    // x = focus_dist, y = focus_range, z = aperture, w = max_coc_px (full-res)
    params1: vec4<f32>,
    // x = half width, y = half height, z = enabled, w = coc_k
    params2: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_dof: DofUniforms;
@group(0) @binding(1) var t_color: texture_2d<f32>;
@group(0) @binding(2) var t_depth: texture_depth_2d;
@group(0) @binding(3) var t_coc: texture_2d<f32>;
@group(0) @binding(4) var t_gather: texture_2d<f32>;
@group(0) @binding(5) var s_linear: sampler;

const TAPS: i32 = 16;
const GOLDEN_ANGLE: f32 = 2.39996323;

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

/// Linear view-space distance for a standard [0,1] depth value.
fn linear_depth(d: f32) -> f32 {
    let n = max(u_dof.params0.z, 0.01);
    let f = max(u_dof.params0.w, n + 0.01);
    return n * f / max(f - d * (f - n), 1e-3);
}

/// Signed normalised CoC (-1 near field .. +1 far field).
fn signed_coc(dist: f32) -> f32 {
    let focus = max(u_dof.params1.x, 0.1);
    let range = max(u_dof.params1.y, 0.0);
    let aperture = max(u_dof.params1.z, 0.5);
    let k = max(u_dof.params2.w, 0.0);
    let d = max(dist, 0.05);
    let excess = abs(d - focus) - range;
    if (excess <= 0.0) {
        return 0.0;
    }
    let e = excess * aperture * k / max(d, 1.0);
    let mag = 1.0 - exp(-e);
    return select(mag, -mag, d < focus);
}

// --- fs_coc: full-res depth -> half-res CoC --------------------------------
@fragment
fn fs_coc(in: VsOut) -> @location(0) vec4<f32> {
    let depth_dims = vec2<i32>(textureDimensions(t_depth));
    let base = vec2<i32>(in.clip_pos.xy * 2.0);
    // Nearest depth of the 2x2 full-res block: keeps sharp foreground edges
    // from inheriting a background CoC.
    var nearest = 1e9;
    for (var y = 0; y < 2; y++) {
        for (var x = 0; x < 2; x++) {
            let p = clamp(base + vec2<i32>(x, y), vec2<i32>(0), depth_dims - 1);
            nearest = min(nearest, linear_depth(textureLoad(t_depth, p, 0)));
        }
    }
    let coc = signed_coc(nearest);
    return vec4<f32>(coc, nearest, abs(coc), 1.0);
}

// --- fs_gather: half-res golden-angle bokeh gather --------------------------
@fragment
fn fs_gather(in: VsOut) -> @location(0) vec4<f32> {
    let uv = clamp(in.uv, vec2<f32>(0.001), vec2<f32>(0.999));
    let half_dims = vec2<f32>(max(u_dof.params2.x, 1.0), max(u_dof.params2.y, 1.0));
    let max_coc_px = max(u_dof.params1.w, 0.0);
    let center = textureSampleLevel(t_coc, s_linear, uv, 0.0);
    let center_coc = center.r;
    let center_lin = center.g;
    // Radius in half-res pixels (max_coc is authored in full-res pixels).
    let radius_px = abs(center_coc) * max_coc_px * 0.5;
    let sharp = textureSampleLevel(t_color, s_linear, uv, 0.0).rgb;
    if (radius_px < 0.5) {
        return vec4<f32>(sharp, abs(center_coc));
    }
    var acc = sharp;
    var wsum = 1.0;
    for (var i = 0; i < TAPS; i++) {
        let fi = f32(i) + 0.5;
        let r_px = sqrt(fi / f32(TAPS)) * radius_px;
        let ang = fi * GOLDEN_ANGLE;
        let off = vec2<f32>(cos(ang), sin(ang)) * r_px / half_dims;
        let tap_uv = clamp(uv + off, vec2<f32>(0.0), vec2<f32>(1.0));
        let tap_coc = textureSampleLevel(t_coc, s_linear, tap_uv, 0.0);
        let tap_radius_px = abs(tap_coc.r) * max_coc_px * 0.5;
        // A tap contributes when its own blur disc reaches this pixel.
        var w = clamp(tap_radius_px / max(r_px, 0.5), 0.0, 1.0);
        // Foreground (nearer) taps bleed over a far background only weakly, so
        // sharp subjects keep their silhouette against a blurred skyline.
        if (tap_coc.g < center_lin - 0.25) {
            let gap = (center_lin - tap_coc.g) / max(center_lin * 0.15, 0.5);
            w *= clamp(1.0 - gap, 0.0, 1.0);
        }
        let tap_col = textureSampleLevel(t_color, s_linear, tap_uv, 0.0).rgb;
        acc += tap_col * w;
        wsum += w;
    }
    return vec4<f32>(acc / max(wsum, 1e-4), abs(center_coc));
}

// --- fs_composite: full-res sharp + half-res bokeh -> full-res --------------
@fragment
fn fs_composite(in: VsOut) -> @location(0) vec4<f32> {
    let uv = clamp(in.uv, vec2<f32>(0.001), vec2<f32>(0.999));
    let sharp = textureSampleLevel(t_color, s_linear, uv, 0.0).rgb;
    if (u_dof.params2.z < 0.5) {
        return vec4<f32>(sharp, 1.0);
    }
    let coc = abs(textureSampleLevel(t_coc, s_linear, uv, 0.0).r);
    let blurred = textureSampleLevel(t_gather, s_linear, uv, 0.0).rgb;
    // Tiny CoCs stay sharp; full max_coc pixels blend fully to the bokeh.
    let w = smoothstep(0.02, 0.55, coc);
    return vec4<f32>(mix(sharp, blurred, w), 1.0);
}

// --- fs_blit: full-res copy (used to write the result back in place) --------
@fragment
fn fs_blit(in: VsOut) -> @location(0) vec4<f32> {
    let uv = clamp(in.uv, vec2<f32>(0.001), vec2<f32>(0.999));
    return vec4<f32>(textureSampleLevel(t_color, s_linear, uv, 0.0).rgb, 1.0);
}
