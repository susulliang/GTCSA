// v0.3.1 shader chunk: ground material stack (prefix `gd_`).
// Owner: WS-P0D. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.

/// Macro-scale albedo variation (8-32 m hue/value drift) in world space.
/// Neutral stub: returns `base` unchanged.
fn gd_macro_albedo(base: vec3<f32>, world_pos: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    return base;
}

/// Macro-scale roughness variation in world space.
/// Neutral stub: returns `rough` unchanged.
fn gd_macro_roughness(rough: f32, world_pos: vec3<f32>) -> f32 {
    return rough;
}

/// Brick/paver seam mask multiplier applied to albedo (1.0 = no seam).
/// Neutral stub: returns 1.0.
fn gd_seam_factor(uv: vec2<f32>, world_pos: vec3<f32>) -> f32 {
    return 1.0;
}
