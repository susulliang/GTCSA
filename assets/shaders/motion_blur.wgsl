// v0.3.1 WS-P3D: camera-only motion blur (depth reprojection + velocity gather).
//
// No per-object velocity buffer exists in the renderer, so the velocity of a
// pixel is derived from its depth: the current depth reconstructs a world
// position (inv_view_proj) which is reprojected through the previous frame's
// view-projection. `velocity = (uv - prev_uv) * shutter`, converted to pixels
// and clamped to `max_velocity`. The blur gathers 10 taps along the velocity
// segment, rejecting taps whose linear depth differs from the centre pixel and
// skipping sky pixels entirely (depth >= 0.9999).
//
// Shared bind group layout:
//   @binding(0) MotionBlurUniforms
//   @binding(1) t_color  HDR scene (also the source for fs_blit)
//   @binding(2) t_depth  scene depth
//   @binding(3) s_linear clamp-to-edge linear sampler

struct MotionBlurUniforms {
    view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // x = width, y = height, z = near, w = far
    params0: vec4<f32>,
    // x = shutter, y = max_velocity_px, z = enabled, w = reserved
    params1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_mb: MotionBlurUniforms;
@group(0) @binding(1) var t_color: texture_2d<f32>;
@group(0) @binding(2) var t_depth: texture_depth_2d;
@group(0) @binding(3) var s_linear: sampler;

const MB_TAPS: i32 = 10;
const SKY_DEPTH: f32 = 0.9999;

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

fn linear_depth(d: f32) -> f32 {
    let n = max(u_mb.params0.z, 0.01);
    let f = max(u_mb.params0.w, n + 0.01);
    return n * f / max(f - d * (f - n), 1e-3);
}

fn sample_depth(dims: vec2<i32>, px: vec2<i32>) -> f32 {
    let p = clamp(px, vec2<i32>(0), dims - 1);
    return textureLoad(t_depth, p, 0);
}

@fragment
fn fs_blur(in: VsOut) -> @location(0) vec4<f32> {
    let dims_f = vec2<f32>(max(u_mb.params0.x, 1.0), max(u_mb.params0.y, 1.0));
    let dims = vec2<i32>(dims_f);
    let uv = clamp(in.uv, vec2<f32>(0.0), vec2<f32>(1.0));
    // Target may be half-res: derive full-res scene pixel from uv, not clip_pos.
    let px = clamp(vec2<i32>(uv * dims_f), vec2<i32>(0), dims - 1);
    let color = textureSampleLevel(t_color, s_linear, uv, 0.0).rgb;
    if (u_mb.params1.z < 0.5) {
        return vec4<f32>(color, 1.0);
    }
    let depth = textureLoad(t_depth, px, 0);
    // Sky has no velocity and must not smear.
    if (depth >= SKY_DEPTH) {
        return vec4<f32>(color, 1.0);
    }

    // Reproject the reconstructed world position through last frame's camera.
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let world_h = u_mb.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
    let world = world_h.xyz / max(world_h.w, 1e-4);
    let prev_clip = u_mb.prev_view_proj * vec4<f32>(world, 1.0);
    if (prev_clip.w <= 1e-4) {
        return vec4<f32>(color, 1.0);
    }
    let prev_ndc = prev_clip.xy / prev_clip.w;
    let prev_uv = vec2<f32>(prev_ndc.x * 0.5 + 0.5, 0.5 - prev_ndc.y * 0.5);
    let shutter = clamp(u_mb.params1.x, 0.0, 1.0);
    let max_vel = max(u_mb.params1.y, 0.0);
    var vel_px = (uv - prev_uv) * shutter * dims_f;
    let speed = length(vel_px);
    if (speed < 0.5 || max_vel < 0.5) {
        return vec4<f32>(color, 1.0);
    }
    if (speed > max_vel) {
        vel_px *= max_vel / speed;
    }

    let center_lin = linear_depth(depth);
    let depth_tol = center_lin * 0.12 + 0.35;
    var acc = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var i = 0; i < MB_TAPS; i++) {
        let t = (f32(i) + 0.5) / f32(MB_TAPS) - 0.5;
        let tap_px = uv * dims_f + vel_px * t;
        let tap_uv = tap_px / dims_f;
        if (tap_uv.x < 0.0 || tap_uv.x > 1.0 || tap_uv.y < 0.0 || tap_uv.y > 1.0) {
            continue;
        }
        let tap_d = sample_depth(dims, vec2<i32>(tap_px));
        if (tap_d >= SKY_DEPTH) {
            continue;
        }
        if (abs(linear_depth(tap_d) - center_lin) > depth_tol) {
            continue;
        }
        let w = 1.0 - 0.55 * abs(t) * 2.0;
        acc += textureSampleLevel(t_color, s_linear, tap_uv, 0.0).rgb * w;
        wsum += w;
    }
    if (wsum < 1e-3) {
        return vec4<f32>(color, 1.0);
    }
    return vec4<f32>(acc / wsum, 1.0);
}

// Full-res copy used by `MotionBlurPass::blit_to`.
@fragment
fn fs_blit(in: VsOut) -> @location(0) vec4<f32> {
    let uv = clamp(in.uv, vec2<f32>(0.001), vec2<f32>(0.999));
    return vec4<f32>(textureSampleLevel(t_color, s_linear, uv, 0.0).rgb, 1.0);
}
