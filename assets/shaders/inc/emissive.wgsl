// v0.3.1 shader chunk: emissive radiance calibration (prefix `em_`).
// Owner: WS-P0B. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.

/// Clamp and energy-normalise final emissive radiance before it is added to
/// the lighting sum. Neutral stub: returns the input unchanged.
fn em_clamp_radiance(radiance: vec3<f32>) -> vec3<f32> {
    return radiance;
}
