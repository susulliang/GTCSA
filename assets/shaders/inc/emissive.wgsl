// v0.3.1 shader chunk: emissive radiance calibration (prefix `em_`).
// Owner: WS-P0B. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.
//
// Curve — hue-preserving soft-knee luminance limiter:
//
//   L  = dot(radiance, vec3(0.2126, 0.7152, 0.0722))      // Rec.709 luma
//   L' = L                                                 if L <= EM_KNEE
//   L' = EM_KNEE + (EM_MAX - EM_KNEE)
//        * (1 - exp(-(L - EM_KNEE) / (EM_MAX - EM_KNEE)))  if L >  EM_KNEE
//   out = radiance * (L' / L)
//
// Parameters: EM_KNEE = 1.8 (compression starts), EM_MAX = 6.0 (asymptote).
// Rationale:
//   * C1 continuous at the knee (dL'/dL = 1 when L == EM_KNEE), so gradients
//     crossing the knee show no visible crease.
//   * Monotonic and strictly bounded by EM_MAX < the 12.0 hard clamp in
//     pbr.wgsl: even a runaway HDR tint cannot clip to flat white, and bloom
//     receives a finite, ordered highlight ramp instead of a saturated slab.
//   * RGB is scaled by the single luminance ratio, so hue and chroma ratios
//     are preserved; a saturated red or amber source rolls off toward its own
//     hue instead of desaturating to white.
//   * `safe = max(radiance, 0)` plus the `!(luma > EM_KNEE)` test make zero,
//     negative and NaN inputs return a finite zero-safe colour (no 0/0).
const EM_KNEE: f32 = 1.8;
const EM_MAX: f32 = 6.0;
const EM_LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

/// Clamp and energy-normalise final emissive radiance before it is added to
/// the lighting sum.
fn em_clamp_radiance(radiance: vec3<f32>) -> vec3<f32> {
    let safe = max(radiance, vec3<f32>(0.0));
    let luma = dot(safe, EM_LUMA);
    // Also catches NaN (comparison is false -> negated -> true) and L == 0.
    if (!(luma > EM_KNEE)) {
        return safe;
    }
    let headroom = EM_MAX - EM_KNEE;
    let compressed = EM_KNEE + headroom * (1.0 - exp(-(luma - EM_KNEE) / headroom));
    return safe * (compressed / luma);
}

/// Apply subtle kinetic neon animation to emissive radiance while keeping the
/// result strictly bounded through `em_clamp_radiance` so bloom / blown-%
/// cannot spike:
///   * Bright cyan/magenta LED billboards: fine scrolling scanline shimmer plus
///     a gentle vertical refresh sweep.
///   * Warm alley neon signs: slow per-sign breathing with occasional subtle
///     ballast micro-flicker on a minority of fixtures.
///
/// Pure helper using only WGSL builtins and constants declared in this chunk.
fn em_kinetic_neon(radiance: vec3<f32>, world_pos: vec3<f32>, time: f32) -> vec3<f32> {
    let safe = max(radiance, vec3<f32>(0.0));
    let luma = dot(safe, EM_LUMA);
    // Early out on dark/zero/NaN pixels; leave non-neon surfaces untouched.
    if (!(luma > 0.01)) {
        return em_clamp_radiance(safe);
    }

    let t = select(0.0, time, time == time);
    let max_c = max(safe.r, max(safe.g, safe.b));
    let min_c = min(safe.r, min(safe.g, safe.b));
    let inv_max = 1.0 / max(max_c, 1e-4);
    let chroma = (max_c - min_c) * inv_max;

    // 1. Bright cyan / magenta LED billboard scanline shimmer.
    let cyan_bias = smoothstep(0.08, 0.32, (min(safe.g, safe.b) - safe.r) * inv_max);
    let magenta_bias = smoothstep(0.08, 0.32, (min(safe.r, safe.b) - safe.g) * inv_max);
    let led_hue = clamp(max(cyan_bias, magenta_bias), 0.0, 1.0);
    let led_w = led_hue * smoothstep(0.18, 0.42, chroma) * smoothstep(0.35, 1.10, luma);

    let scanline = 0.5 + 0.5 * sin(world_pos.y * 18.0 - t * 2.4);
    let sweep_raw = 0.5 + 0.5 * sin(world_pos.y * 0.55 - t * 0.9 + (world_pos.x + world_pos.z) * 0.08);
    let led_mod = 1.0 - 0.06 * scanline + 0.04 * smoothstep(0.82, 1.0, sweep_raw);

    // 2. Warm alley neon breathing and subtle occasional micro-flicker.
    let warm_bias = smoothstep(0.08, 0.35, (safe.r - safe.b) * inv_max);
    let neon_w = warm_bias
        * smoothstep(0.16, 0.40, chroma)
        * smoothstep(0.18, 0.65, luma)
        * (1.0 - smoothstep(2.6, 4.2, luma));

    let cell = floor(world_pos * 0.35);
    let seed = fract(sin(dot(cell, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
    let breath = 0.04 * sin(t * (1.4 + seed * 1.1) + seed * 6.2831853);
    let flicker_gate = step(0.75, seed);
    let f_pulse = sin(t * (17.0 + seed * 9.0) + seed * 41.0)
        * sin(t * (5.3 + seed * 3.1) + seed * 19.0);
    let flicker_dip = smoothstep(0.72, 0.96, f_pulse) * 0.11 * flicker_gate;
    let neon_mod = 1.0 + breath - flicker_dip;

    let mod_factor = clamp(mix(1.0, led_mod, led_w) * mix(1.0, neon_mod, neon_w), 0.82, 1.04);
    return em_clamp_radiance(safe * mod_factor);
}
