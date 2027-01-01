// v0.3.1 shader chunk: foliage translucency & wind (prefix `fol_`).
// Owner: WS-P2E. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.

/// Subsurface/translucency radiance added on top of direct lighting. Neutral
/// stub returns vec3(0.0).
fn fol_translucency(albedo: vec3<f32>, n_dot_l: f32) -> vec3<f32> {
    return vec3<f32>(0.0);
}

/// World-space wind displacement for foliage vertices. Neutral stub returns
/// vec3(0.0).
fn fol_wind_offset(world_pos: vec3<f32>, time: f32, strength: f32) -> vec3<f32> {
    return vec3<f32>(0.0);
}
