// v0.3.1 shader chunk: detail maps (prefix `dm_`).
// Owner: WS-P2A. Prepended after common.wgsl and before the PBR body.
//
// Procedural detail layering in UV space (no extra bindings, no textures): a
// two-scale albedo grain and a matching two-scale micro-bump normal
// perturbation derived from the same detail height field.
//
// Scales (in mesh-UV tiles, matching the existing non-ground UV convention):
//   * fine grain   ~96 cycles/tile (weight 0.58)
//   * mid mottle   ~31 cycles/tile (weight 0.42)
//
// Amplitude budget:
//   * albedo: +-3.5% value (combined two-scale field, zero-mean)
//   * normal: ~0.02-0.03 rad typical micro-bump tilt (max ~0.06 rad)
//
// A `weight` of 0.0 returns the inputs unchanged (bit-exact identity), which
// pbr.wgsl passes for ground materials (they own the `gd_` aggregate normal),
// emissive panels, glass/polished metal and clearcoat surfaces. pbr.wgsl also
// fades `weight` out between 18 m and 55 m so the procedural grain never
// shimmers at distance. Detail maps were implemented procedurally instead of
// adding new texture bindings so the group(1) layout (bindings 0..7, including
// the ground stack at 4..7) stays untouched for streaming and every existing
// material.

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

/// Two-scale detail height field in ~[0, 1]: fine grain (~96 cycles/tile)
/// plus mid mottling (~31 cycles/tile).
fn dm_height(uv: vec2<f32>) -> f32 {
    let fine = dm_vnoise2(uv * 96.0 + vec2<f32>(1.7, 9.2));
    let mid = dm_vnoise2(uv * 31.0 + vec2<f32>(6.3, 2.8));
    return fine * 0.58 + mid * 0.42;
}

/// Detail-scale albedo modulation: two-scale zero-mean grain, +-3.5% value.
fn dm_albedo(base: vec3<f32>, uv: vec2<f32>, weight: f32) -> vec3<f32> {
    if (weight <= 0.0) {
        return base;
    }
    let w = clamp(weight, 0.0, 1.0);
    let h = dm_height(uv);
    let d = (h - 0.5) * 0.07 * w;
    return max(base * (1.0 + d), vec3<f32>(0.0));
}

/// Detail-scale normal perturbation: finite-difference gradient of the
/// two-scale detail height field, applied in a tangent basis built from `n`
/// alone (tangent-frame agnostic, ~0.02-0.03 rad typical tilt). Kept subtle so
/// smooth surfaces keep clean reflections.
fn dm_normal(n: vec3<f32>, uv: vec2<f32>, weight: f32) -> vec3<f32> {
    let w = clamp(weight, 0.0, 1.0);
    if (w <= 0.0) {
        return n;
    }
    let e = 0.006;
    let h0 = dm_height(uv);
    let hx = dm_height(uv + vec2<f32>(e, 0.0)) - h0;
    let hy = dm_height(uv + vec2<f32>(0.0, e)) - h0;
    // Pick a helper axis that is never parallel to n.
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let t = normalize(cross(n, helper));
    let b = cross(n, t);
    let k = 0.12 * w;
    return normalize(n - t * (hx * k) - b * (hy * k));
}
