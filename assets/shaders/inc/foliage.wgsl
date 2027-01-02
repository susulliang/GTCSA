// v0.3.1 shader chunk: foliage translucency & wind (prefix `fol_`).
// Owner: WS-P2E. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.
//
// Foliage marker convention: `tint_snow.w == 3.0` (range (2.5, 3.5)) marks a
// double-sided leaf-card instance. It does not collide with clearcoat's
// reserved [-0.5, 0), the interior view-mode band (-1.5, -0.5), the
// bullet-time target band (< -1.5), snow weight [0, 1.5) or the cream facade
// flag (>= 1.5, which pbr.wgsl excludes via `fol_weight`). `fol_weight` is the
// single gate for translucency and wind so bark, stone and planters keep the
// neutral path.

/// Marker value stored in `InstanceData::tint_snow.w` for foliage materials.
const FOL_FLAG_W: f32 = 3.0;

/// 1.0 for a foliage instance, 0.0 for every other material. Gate for both
/// `fol_translucency` and `fol_wind_offset`.
fn fol_weight(tint_snow: vec4<f32>) -> f32 {
    if (tint_snow.w > FOL_FLAG_W - 0.5 && tint_snow.w < FOL_FLAG_W + 0.5) {
        return 1.0;
    }
    return 0.0;
}

/// Subsurface/translucency radiance added on top of direct lighting.
///
/// Thin leaf cards transmit warm-green light when the sun sits behind them
/// (`n_dot_l < 0`) and along grazing silhouettes, and drop to a small ambient
/// transmission floor on front-lit faces. The result is an additive light
/// contribution scaled by the leaf albedo, bounded so a dense crown cannot
/// blow out. Neutral (vec3(0.0)) for non-foliage materials is the caller's
/// concern via `fol_weight`.
fn fol_translucency(albedo: vec3<f32>, n_dot_l: f32) -> vec3<f32> {
    let ndl = clamp(n_dot_l, -1.0, 1.0);
    // 1 when the sun is behind the leaf, 0 when it is in front.
    let back_lit = clamp(-ndl, 0.0, 1.0);
    // Peaks at grazing angles where the light path through the blade is long.
    let graze = 1.0 - abs(ndl);
    let through = clamp(0.55 * back_lit + 0.45 * graze, 0.0, 1.0);
    // Warm-green transmission filter: leaves pass more red/yellow than blue.
    let pass_tint = vec3<f32>(1.10, 1.00, 0.58);
    let radiance = albedo * pass_tint * (0.04 + 0.24 * through);
    return min(radiance, vec3<f32>(0.30));
}

/// World-space wind displacement for foliage vertices (metres).
///
/// Two slow travelling waves in XZ plus a small high-frequency leaf flutter in
/// Y. Phases depend only on `world_pos` and `time`, so the sway is deterministic
/// and coherent across a row of trees without any per-instance state. Peak
/// amplitude is 0.04 m * strength (0.02-0.06 m for strength in [0.5, 1.5]).
fn fol_wind_offset(world_pos: vec3<f32>, time: f32, strength: f32) -> vec3<f32> {
    let s = clamp(strength, 0.0, 1.5);
    if (s <= 0.0) {
        return vec3<f32>(0.0);
    }
    let p = world_pos;
    let phase = p.x * 0.35 + p.z * 0.27 + p.y * 0.16;
    let sway_x = sin(time * 1.35 + phase) * 0.65
        + sin(time * 2.17 + phase * 1.7 + 1.3) * 0.35;
    let sway_z = cos(time * 1.11 + phase * 1.3 + 0.7) * 0.65
        + sin(time * 2.63 + phase * 0.8 + 2.1) * 0.35;
    let flutter = sin(time * 5.3 + p.x * 2.9 + p.z * 2.3 + p.y * 1.9);
    let amp = 0.04 * s;
    return vec3<f32>(sway_x * amp, flutter * amp * 0.25, sway_z * amp);
}
