// v0.3.1 shader chunk: layered material upgrade (prefix `sl_`).
// Owner: WS-P2A. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.

/// Layered base albedo (detail/macro/edge-wear layers). Neutral stub returns
/// `base` unchanged.
fn sl_albedo(base: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return base;
}

/// Layered roughness response. Neutral stub returns `rough` unchanged.
fn sl_roughness(rough: f32, world_pos: vec3<f32>) -> f32 {
    return rough;
}

/// Layered shading normal (returns a normalised normal). Neutral stub returns
/// `n` unchanged.
fn sl_normal(n: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return n;
}
