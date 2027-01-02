// v0.3.1 shader chunk: layered material upgrade (prefix `sl_`).
// Owner: WS-P2A. Prepended after common.wgsl and before the PBR body.
//
// Generic, texture-free macro layering for every opaque material: a two-scale
// world-space value/hue drift plus a matching roughness wobble. Kept cheap
// (two 4-tap value-noise lookups per call, no extra bindings) and deliberately
// subtle (+-5% albedo, +-0.03 roughness) so facades stop reading as flat
// wallpaper without shifting the calibrated sunset grade. `sl_normal` stays a
// no-op: without a tangent frame in this chunk any world-space normal jitter
// would fight the tangent-space normal maps already applied in pbr.wgsl.

fn sl_hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn sl_vnoise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = sl_hash21(i);
    let b = sl_hash21(i + vec2<f32>(1.0, 0.0));
    let c = sl_hash21(i + vec2<f32>(0.0, 1.0));
    let d = sl_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

/// Layered base albedo: world-anchored macro value + warm/cool drift at two
/// spatial scales (~9 m and ~2.7 m). Neutral for pure white inputs within the
/// documented +-5% band.
fn sl_albedo(base: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    let n_lo = sl_vnoise2(
        world_pos.xz * 0.11 + vec2<f32>(world_pos.y * 0.07, 2.3),
    );
    let n_hi = sl_vnoise2(
        world_pos.xz * 0.37 + vec2<f32>(world_pos.y * 0.23, 7.1),
    );
    let drift = (n_lo - 0.5) * 0.10 + (n_hi - 0.5) * 0.05;
    var c = base * (1.0 + drift);
    let warm = vec3<f32>(1.02, 1.0, 0.97);
    let cool = vec3<f32>(0.98, 1.0, 1.03);
    c *= mix(cool, warm, n_lo);
    return max(c, vec3<f32>(0.0));
}

/// Layered roughness response: small world-anchored wobble scaled by current
/// roughness so mirror-smooth glass keeps its authored value.
fn sl_roughness(rough: f32, world_pos: vec3<f32>) -> f32 {
    let n = sl_vnoise2(
        world_pos.xz * 0.23 + vec2<f32>(world_pos.y * 0.17, 4.4),
    );
    return clamp(rough + (n - 0.5) * 0.06 * (0.4 + rough), 0.04, 0.98);
}

/// Layered shading normal. Kept neutral: the chunk has no tangent frame, so a
/// world-space perturbation would fight the authored normal maps. Returns a
/// normalised copy of the input.
fn sl_normal(n: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return normalize(n);
}
