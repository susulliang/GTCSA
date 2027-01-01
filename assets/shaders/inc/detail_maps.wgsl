// v0.3.1 shader chunk: detail maps (prefix `dm_`).
// Owner: WS-P2A. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.

/// Detail-scale albedo modulation in UV space. Neutral stub returns `base`
/// unchanged.
fn dm_albedo(base: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    return base;
}

/// Detail-scale normal perturbation (returns a normalised normal). Neutral
/// stub returns `n` unchanged.
fn dm_normal(n: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    return n;
}
