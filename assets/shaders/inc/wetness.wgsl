// v0.3.1 shader chunk: wetness & monsoon regime (prefix `wet_`).
// Owner: WS-P1E. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.

/// Wet-surface albedo response. Neutral stub returns `albedo` unchanged.
fn wet_surface_albedo(albedo: vec3<f32>, wet: f32) -> vec3<f32> {
    return albedo;
}

/// Wet-surface roughness response. Neutral stub returns `rough` unchanged.
fn wet_surface_roughness(rough: f32, wet: f32) -> f32 {
    return rough;
}

/// Extra puddle coverage mask in [0, 1] (0 = no puddles). Neutral stub
/// returns 0.0.
fn wet_puddle_mask(world_pos: vec3<f32>, wet: f32) -> f32 {
    return 0.0;
}
