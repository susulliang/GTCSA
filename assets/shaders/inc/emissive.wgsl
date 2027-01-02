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
