// v0.3.1 WS-P3D: GPU auto-exposure (log-average luminance reduction + adaptive EV).
//
// Three tiny fragment passes, all standalone (no common.wgsl dependency):
//   fs_luma   full-res HDR -> 64x64 Rgba16Float  (r = log2(luma), g = luma)
//   fs_reduce 64x64 -> 8x8 Rgba16Float           (r = mean log2 luma)
//   fs_adapt  8x8 -> 1x1 Rgba16Float             (r = linear exposure multiplier)
//
// `fs_adapt` reads the previous exposure from the ping-pong `t_prev` 1x1 target
// and writes the new one, so the eye adaptation is fully GPU-resident: the
// composite pass samples the current 1x1 exposure texture directly.
//
// Adaptation uses exp(-dt / tau) with asymmetric time constants:
//   * scene brighter than the adapted state (target exposure < current):
//     tau = tau_brighten (1.5 s) — the iris closes quickly,
//   * scene darker (target exposure > current):
//     tau = tau_darken (3.0 s) — the eye opens slowly.
//
// `snap > 0.5` (first frame after start / resize / re-enable) jumps straight to
// the target so captures are deterministic; `lock_on > 0.5` pins the output to
// `lock_exposure` (capture `--exposure-lock`).
//
// One bind group layout is shared by all three entry points:
//   @binding(0) ExposureUniforms
//   @binding(1) texture_2d<f32> + @binding(2) linear clamp sampler (fs_luma source)
//   @binding(3) t_luma  (64x64 for fs_reduce, 8x8 for fs_adapt)
//   @binding(4) t_prev  (1x1 previous exposure for fs_adapt; dummy otherwise)

struct ExposureUniforms {
    // x = dt (s), y = bias (EV stops), z = ev_min, w = ev_max
    params0: vec4<f32>,
    // x = tau_brighten (s), y = tau_darken (s), z = min_exposure, w = max_exposure
    params1: vec4<f32>,
    // x = snap (1 = first frame), y = lock_on (1 = pinned), z = lock_exposure, w = enabled
    params2: vec4<f32>,
    // x = key luminance (mid-grey), y = reserved, z = reserved, w = reserved
    params3: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_exp: ExposureUniforms;
@group(0) @binding(1) var t_src: texture_2d<f32>;
@group(0) @binding(2) var s_linear: sampler;
@group(0) @binding(3) var t_luma: texture_2d<f32>;
@group(0) @binding(4) var t_prev: texture_2d<f32>;

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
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
    return out;
}

// Full-res HDR -> 64x64 log-luminance. Four bilinear taps per output texel
// approximate a box downsample; luminance is clamped to [1e-4, 16] so a single
// sun disc or pure-black pixel cannot dominate the log-average.
@fragment
fn fs_luma(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let inv_dst = 1.0 / 64.0;
    let uv = pos.xy * inv_dst;
    let o = vec2<f32>(0.25 * inv_dst);
    let c0 = textureSampleLevel(t_src, s_linear, clamp(uv + vec2<f32>(-o.x, -o.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
    let c1 = textureSampleLevel(t_src, s_linear, clamp(uv + vec2<f32>( o.x, -o.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
    let c2 = textureSampleLevel(t_src, s_linear, clamp(uv + vec2<f32>(-o.x,  o.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
    let c3 = textureSampleLevel(t_src, s_linear, clamp(uv + vec2<f32>( o.x,  o.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
    var avg = 0.25 * (luma(max(c0, vec3<f32>(0.0))) + luma(max(c1, vec3<f32>(0.0)))
        + luma(max(c2, vec3<f32>(0.0))) + luma(max(c3, vec3<f32>(0.0))));
    avg = clamp(avg, 1e-4, 16.0);
    return vec4<f32>(log2(avg), avg, 0.0, 1.0);
}

// 64x64 -> 8x8 mean of log2 luminance.
@fragment
fn fs_reduce(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let origin = vec2<i32>(pos.xy) * 8;
    var sum_log = 0.0;
    var sum_lin = 0.0;
    for (var y = 0; y < 8; y++) {
        for (var x = 0; x < 8; x++) {
            let v = textureLoad(t_luma, origin + vec2<i32>(x, y), 0);
            sum_log += v.r;
            sum_lin += v.g;
        }
    }
    return vec4<f32>(sum_log / 64.0, sum_lin / 64.0, 0.0, 1.0);
}

// 8x8 -> 1x1 linear exposure multiplier.
@fragment
fn fs_adapt(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    _ = pos;
    var sum_log = 0.0;
    for (var y = 0; y < 8; y++) {
        for (var x = 0; x < 8; x++) {
            sum_log += textureLoad(t_luma, vec2<i32>(x, y), 0).r;
        }
    }
    let avg_log = sum_log / 64.0;
    let avg_luma = exp2(avg_log);

    let min_exp = max(u_exp.params1.z, 1e-4);
    let max_exp = max(u_exp.params1.w, min_exp);
    let bias = u_exp.params0.y;
    let ev_min = u_exp.params0.z;
    let ev_max = u_exp.params0.w;
    let key = max(u_exp.params3.x, 1e-4);

    // Target exposure in EV stops: exposure = 2^(log2(key) - avg_log2_luma + bias).
    let ev_target = clamp(log2(key) - avg_log + bias, ev_min, ev_max);
    let target_exp = clamp(exp2(ev_target), min_exp, max_exp);

    let prev = clamp(textureLoad(t_prev, vec2<i32>(0, 0), 0).r, min_exp, max_exp);
    var out_exp = target_exp;
    if (u_exp.params2.x < 0.5) {
        // Asymmetric adaptation: target < prev means the scene got brighter and
        // the iris closes (tau_brighten); target > prev means it got darker and
        // the iris opens slowly (tau_darken).
        let tau = select(u_exp.params1.y, u_exp.params1.x, target_exp < prev);
        let dt = max(u_exp.params0.x, 0.0);
        let k = 1.0 - exp(-dt / max(tau, 1e-3));
        out_exp = clamp(mix(prev, target_exp, k), min_exp, max_exp);
    }
    if (u_exp.params2.y > 0.5) {
        out_exp = clamp(u_exp.params2.z, min_exp, max_exp);
    }
    return vec4<f32>(out_exp, target_exp, avg_luma, 1.0);
}
