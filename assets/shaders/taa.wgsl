// v0.3.1 WS-P1B: temporal anti-aliasing resolve pass.
//
// Camera-only reprojection (no per-object velocity buffer exists): the current
// depth buffer reconstructs a world position which is projected through the
// previous frame's view-projection. The previous history is sampled bilinearly,
// clipped to a variance-clipped YCoCg neighbourhood box built from the 3x3
// current-frame texels, and blended with the current HDR colour.
//
// Bind group 0 layout (see crates/engine_render/src/taa.rs):
//   @binding(0) TaaUniforms (prev_view_proj, inv_view_proj, params, params2)
//   @binding(1) current HDR colour (texture_2d<f32>, textureLoad)
//   @binding(2) scene depth (texture_depth_2d, textureLoad)
//   @binding(3) previous history (texture_2d<f32>, bilinear textureSampleLevel)
//   @binding(4) linear clamp-to-edge sampler for the history texture

struct TaaUniforms {
    prev_view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // x = blend (current-frame weight 0..1), y = sharpen (0..2),
    // z = history_valid (1 = history has a resolved frame), w = reserved
    params: vec4<f32>,
    // x = width, y = height, z = near, w = far
    params2: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_taa: TaaUniforms;
@group(0) @binding(1) var t_current: texture_2d<f32>;
@group(0) @binding(2) var t_depth: texture_depth_2d;
@group(0) @binding(3) var t_history: texture_2d<f32>;
@group(0) @binding(4) var s_history: sampler;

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

fn rgb_to_ycocg(c: vec3<f32>) -> vec3<f32> {
    let y = dot(c, vec3<f32>(0.25, 0.5, 0.25));
    let co = dot(c, vec3<f32>(0.5, 0.0, -0.5));
    let cg = dot(c, vec3<f32>(-0.25, 0.5, -0.25));
    return vec3<f32>(y, co, cg);
}

fn ycocg_to_rgb(y: vec3<f32>) -> vec3<f32> {
    let tmp = y.x - y.z;
    let r = tmp + y.y;
    let g = y.x + y.z;
    let b = tmp - y.y;
    return vec3<f32>(r, g, b);
}

fn clamp_pixel(p: vec2<i32>, max_p: vec2<i32>) -> vec2<i32> {
    return min(max(p, vec2<i32>(0, 0)), max_p);
}

@fragment
fn fs_resolve(in: VsOut) -> @location(0) vec4<f32> {
    let dims_u = textureDimensions(t_current);
    let dims = vec2<f32>(f32(dims_u.x), f32(dims_u.y));
    let max_p = vec2<i32>(i32(dims_u.x) - 1, i32(dims_u.y) - 1);
    let pixel = clamp_pixel(vec2<i32>(i32(in.clip_pos.x), i32(in.clip_pos.y)), max_p);
    let current = textureLoad(t_current, pixel, 0);
    let blend = clamp(u_taa.params.x, 0.0, 1.0);

    // First frame after creation / resize / reset, or a pure-current blend:
    // no history to trust.
    if (u_taa.params.z < 0.5 || blend >= 0.999) {
        return vec4<f32>(current.rgb, current.a);
    }

    let depth = textureLoad(t_depth, pixel, 0);

    // --- Reprojection: current pixel -> world -> previous screen UV ---------
    let uv = (vec2<f32>(f32(pixel.x) + 0.5, f32(pixel.y) + 0.5)) / dims;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let near = max(u_taa.params2.z, 1.0e-4);
    let far = max(u_taa.params2.w, near + 1.0e-3);
    let depth_ok = depth >= 0.0 && depth <= 1.0;
    var reproject_ok = depth_ok;

    var prev_uv = uv;
    if (depth >= 0.99999) {
        // Sky / far plane: rotate the view direction only (no translation).
        let world_dir = (u_taa.inv_view_proj * vec4<f32>(ndc, 1.0, 0.0)).xyz;
        let prev_clip = u_taa.prev_view_proj * vec4<f32>(world_dir, 0.0);
        let w_ok = prev_clip.w > 1.0e-6;
        let inv_w = select(1.0, 1.0 / max(prev_clip.w, 1.0e-6), w_ok);
        prev_uv = vec2<f32>(
            prev_clip.x * inv_w * 0.5 + 0.5,
            0.5 - prev_clip.y * inv_w * 0.5,
        );
        reproject_ok = reproject_ok && w_ok;
    } else {
        let world_h = u_taa.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
        let w_ok = abs(world_h.w) > 1.0e-7;
        let inv_w = select(1.0, 1.0 / select(1.0, world_h.w, w_ok), w_ok);
        let world = world_h.xyz * inv_w;
        // Linear view depth sanity check against the camera near/far range.
        let lin_denom = far - depth * (far - near);
        let lin_depth = (near * far) / max(lin_denom, 1.0e-4);
        let prev_clip = u_taa.prev_view_proj * vec4<f32>(world, 1.0);
        let prev_w_ok = prev_clip.w > 1.0e-6;
        let prev_inv_w = select(1.0, 1.0 / max(prev_clip.w, 1.0e-6), prev_w_ok);
        prev_uv = vec2<f32>(
            prev_clip.x * prev_inv_w * 0.5 + 0.5,
            0.5 - prev_clip.y * prev_inv_w * 0.5,
        );
        reproject_ok = reproject_ok
            && w_ok
            && prev_w_ok
            && lin_depth > 0.0
            && lin_depth <= far * 1.001;
    }

    let in_bounds = prev_uv.x >= 0.0
        && prev_uv.x <= 1.0
        && prev_uv.y >= 0.0
        && prev_uv.y <= 1.0;
    if (!reproject_ok || !in_bounds) {
        return vec4<f32>(current.rgb, current.a);
    }

    // --- 3x3 neighbourhood statistics in YCoCg (variance clipping) ----------
    var m1 = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    var lo = vec3<f32>(1.0e30);
    var hi = vec3<f32>(-1.0e30);
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let p = clamp_pixel(pixel + vec2<i32>(dx, dy), max_p);
            let c = rgb_to_ycocg(textureLoad(t_current, p, 0).rgb);
            m1 = m1 + c;
            m2 = m2 + c * c;
            lo = min(lo, c);
            hi = max(hi, c);
        }
    }
    let mean = m1 * (1.0 / 9.0);
    let variance = max(m2 * (1.0 / 9.0) - mean * mean, vec3<f32>(0.0));
    let sigma = sqrt(variance);
    let gamma = 1.25;
    let clip_lo = max(lo, mean - gamma * sigma);
    let clip_hi = min(hi, mean + gamma * sigma);

    // --- History sample + clip + blend --------------------------------------
    let hist = textureSampleLevel(t_history, s_history, prev_uv, 0.0);
    let hist_ok = all(abs(hist.rgb) < vec3<f32>(1.0e20));
    let hist_ycocg = rgb_to_ycocg(hist.rgb);
    let clipped = ycocg_to_rgb(clamp(hist_ycocg, clip_lo, clip_hi));

    var resolved = mix(clipped, current.rgb, blend);

    // Optional light unsharp mask on top of the resolve (TaaParams.sharpen).
    // RCAS in post_grade.wgsl stays the primary sharpen; keep this at 0 when
    // RCAS is active to avoid double sharpening.
    let sharpen = clamp(u_taa.params.y, 0.0, 2.0);
    if (sharpen > 0.0) {
        let mean_rgb = ycocg_to_rgb(mean);
        resolved = max(resolved + (current.rgb - mean_rgb) * (sharpen * 0.25), vec3<f32>(0.0));
    }

    if (!hist_ok) {
        resolved = current.rgb;
    }

    return vec4<f32>(resolved, current.a);
}
