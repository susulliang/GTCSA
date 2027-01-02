// v0.3.1 shader chunk: layered material upgrade (prefix `sl_`).
// Owner: WS-P2A. Prepended after common.wgsl and before the PBR body.
//
// Generic, texture-free macro layering for every opaque material: a two-scale
// world-space value/hue drift, a low-contrast vertical streak drift for walls
// (breaks repeated window bands / monogram tiles without reading as dirt
// blobs) and a matching roughness wobble. Kept cheap (two 4-tap value-noise
// lookups per call, no extra bindings).
//
// Amplitude budget (documented for the material board):
//   * value drift:  +-4% (low scale, ~9 m) +-1.5% (high scale, ~2.7 m)
//                   +-2.25% (wall streak, ~5 m wide x ~23 m tall) -> <= ~7.8%
//   * hue drift:    +-2% warm/cool
//   * roughness:    +-0.05 * (0.5 + rough) -> ~+-0.03 at rough 0.7
// A `weight` of 0.0 returns the inputs unchanged (bit-exact identity), which
// pbr.wgsl passes for ground materials (they own the `gd_` stack), emissive
// panels, glass/polished metal and clearcoat surfaces.
//
// `sl_normal` stays a no-op: without a tangent frame in this chunk any
// world-space normal jitter would fight the tangent-space normal maps already
// applied in pbr.wgsl.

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
/// spatial scales (~9 m and ~2.7 m), plus a vertical streak drift on walls.
/// Neutral (returns `base` unchanged) when `weight <= 0.0`.
fn sl_albedo(
    base: vec3<f32>,
    world_pos: vec3<f32>,
    normal: vec3<f32>,
    weight: f32,
) -> vec3<f32> {
    if (weight <= 0.0) {
        return base;
    }
    let w = clamp(weight, 0.0, 1.0);
    let n_lo = sl_vnoise2(
        world_pos.xz * 0.11 + vec2<f32>(world_pos.y * 0.07, 2.3),
    );
    let n_hi = sl_vnoise2(
        world_pos.xz * 0.37 + vec2<f32>(world_pos.y * 0.23, 7.1),
    );
    var drift = ((n_lo - 0.5) * 0.08 + (n_hi - 0.5) * 0.03) * w;

    // Vertical walls: long, low-contrast vertical streaks anchored to the
    // wall's horizontal world coordinate. ~5 m across, ~23 m tall; this is the
    // facade wallpaper breaker (repeated window bands / monogram grids).
    let wall = 1.0 - smoothstep(0.35, 0.75, abs(normal.y));
    if (wall > 0.01) {
        let hcoord = world_pos.x * abs(normal.z) + world_pos.z * abs(normal.x);
        let streak = sl_vnoise2(
            vec2<f32>(hcoord * 0.19, world_pos.y * 0.043) + vec2<f32>(4.1, 9.3),
        );
        drift += (streak - 0.5) * 0.045 * wall * w;
    }

    var c = base * (1.0 + drift);
    let warm = vec3<f32>(1.018, 1.0, 0.978);
    let cool = vec3<f32>(0.982, 1.0, 1.024);
    c *= mix(cool, warm, n_lo);
    return max(c, vec3<f32>(0.0));
}

/// Layered roughness response: small world-anchored wobble scaled by current
/// roughness so mirror-smooth surfaces keep their authored value. Neutral
/// (returns `rough` unchanged) when `weight <= 0.0`.
fn sl_roughness(rough: f32, world_pos: vec3<f32>, weight: f32) -> f32 {
    if (weight <= 0.0) {
        return rough;
    }
    let w = clamp(weight, 0.0, 1.0);
    let n = sl_vnoise2(
        world_pos.xz * 0.23 + vec2<f32>(world_pos.y * 0.17, 4.4),
    );
    return clamp(rough + (n - 0.5) * 0.05 * (0.5 + rough) * w, 0.04, 0.98);
}

/// Layered shading normal. Kept neutral: the chunk has no tangent frame, so a
/// world-space perturbation would fight the authored normal maps. Returns a
/// normalised copy of the input.
fn sl_normal(n: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return normalize(n);
}
