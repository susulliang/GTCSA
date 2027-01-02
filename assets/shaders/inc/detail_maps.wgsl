// v0.3.1 shader chunk: detail maps (prefix `dm_`).
// Owner: WS-P2A. Prepended after common.wgsl and before the PBR body.
//
// Procedural detail layering in UV space (no extra bindings, no textures): a
// two-scale albedo grain and a subtle micro-bump normal perturbation. Neutral
// for non-ground materials in the sense that it only adds +-3% value variation
// and a ~0.02 rad normal wobble, cheap (two 4-tap value noises / 3 noises for
// the normal) and stable across frames because it is anchored to the mesh UVs.

fn dm_hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn dm_vnoise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = dm_hash21(i);
    let b = dm_hash21(i + vec2<f32>(1.0, 0.0));
    let c = dm_hash21(i + vec2<f32>(0.0, 1.0));
    let d = dm_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

/// Detail-scale albedo modulation in UV space: fine grain (~96 cycles/tile)
/// plus mid mottling (~31 cycles/tile), +-3% combined.
fn dm_albedo(base: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let a = dm_vnoise2(uv * 96.0 + vec2<f32>(1.7, 9.2));
    let b = dm_vnoise2(uv * 31.0 + vec2<f32>(6.3, 2.8));
    let d = (a - 0.5) * 0.06 + (b - 0.5) * 0.04;
    return max(base * (1.0 + d), vec3<f32>(0.0));
}

/// Detail-scale normal perturbation: a small noise-gradient micro-bump applied
/// in a tangent basis built from `n` alone (tangent-frame agnostic, ~0.02 rad
/// tilt). Kept subtle so smooth glass keeps clean reflections.
fn dm_normal(n: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let p = uv * 48.0;
    let c = dm_vnoise2(p);
    let dx = dm_vnoise2(p + vec2<f32>(0.15, 0.0)) - c;
    let dy = dm_vnoise2(p + vec2<f32>(0.0, 0.15)) - c;
    // Pick a helper axis that is never parallel to n.
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let t = normalize(cross(n, helper));
    let b = cross(n, t);
    return normalize(n - t * (dx * 0.35) - b * (dy * 0.35));
}
