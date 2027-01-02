// v0.3.1 shader chunk: wetness & monsoon regime (prefix `wet_`).
// Owner: WS-P1E. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.

// Puddle coverage computed by `wet_puddle_mask` for the current fragment.
// pbr.wgsl calls `wet_puddle_mask(wp, wet)` before the surface-response hooks,
// so `wet_surface_albedo` / `wet_surface_roughness` (whose fixed signatures only
// receive `wet`) can read the same basin mask for this fragment.
var<private> wet_last_puddle: f32 = 0.0;

fn wet_hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + vec3<f32>(dot(p3, p3.yzx + vec3<f32>(33.33)));
    return fract((p3.x + p3.y) * p3.z);
}

fn wet_value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = wet_hash21(i);
    let b = wet_hash21(i + vec2<f32>(1.0, 0.0));
    let c = wet_hash21(i + vec2<f32>(0.0, 1.0));
    let d = wet_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

/// 4-octave value-noise fbm (no loop longer than 8 iterations), ~[0, 0.94].
fn wet_fbm(p: vec2<f32>) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 4; i = i + 1) {
        sum = sum + amp * wet_value_noise(q);
        q = q * 2.03 + vec2<f32>(17.3, 9.1);
        amp = amp * 0.5;
    }
    return sum;
}

/// Procedural world-space puddle basins. Low-frequency warped fbm picks the
/// low ground where water collects (~12 m basins); a finer octave roughens the
/// shoreline and leaves scattered satellite puddles. Coverage grows with
/// wetness and the mask is exactly 0 when the surface is dry.
fn wet_puddle_mask(world_pos: vec3<f32>, wet: f32) -> f32 {
    let w = clamp(wet, 0.0, 1.0);
    if (w <= 0.0) {
        wet_last_puddle = 0.0;
        return 0.0;
    }
    let p = world_pos.xz * 0.085;
    let warp = vec2<f32>(
        wet_value_noise(p * 0.5 + vec2<f32>(3.1, 7.7)),
        wet_value_noise(p * 0.5 + vec2<f32>(9.4, 1.6)),
    ) - vec2<f32>(0.5, 0.5);
    let basin = wet_fbm(p + warp * 1.6);
    let detail = wet_fbm(p * 2.7 + vec2<f32>(11.3, 5.1));
    let field = basin * 0.78 + detail * 0.22;
    // Drizzle only fills the deepest basins; a downpour floods most low ground.
    let lo = mix(0.66, 0.54, w);
    let hi = lo + 0.075;
    let mask = smoothstep(lo, hi, field) * smoothstep(0.0, 0.18, w);
    wet_last_puddle = mask;
    return mask;
}

/// Wet-surface albedo response. Water replaces diffuse scattering with a thin
/// specular film: darken (0.80 damp -> 0.60 standing water) and lift saturation
/// slightly. Exactly neutral at wet = 0.
fn wet_surface_albedo(albedo: vec3<f32>, wet: f32) -> vec3<f32> {
    let w = clamp(wet, 0.0, 1.0);
    if (w <= 0.0) {
        return albedo;
    }
    let puddle = clamp(wet_last_puddle, 0.0, 1.0) * w;
    let luma = dot(albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
    let sat = mix(vec3<f32>(luma), albedo, 1.0 + 0.10 * w + 0.12 * puddle);
    let scale = mix(1.0, mix(0.80, 0.60, puddle), w);
    return max(sat, vec3<f32>(0.0)) * scale;
}

/// Wet-surface roughness response. A damp film pulls rough matte surfaces down
/// to ~0.30-0.37; standing water in basins drops toward 0.07 (near-mirror for
/// the env/SSR reflection path). Smooth blend on wetness + puddle mask; never
/// roughens an already glossy surface and exactly neutral at wet = 0.
fn wet_surface_roughness(rough: f32, wet: f32) -> f32 {
    let w = clamp(wet, 0.0, 1.0);
    if (w <= 0.0) {
        return rough;
    }
    let puddle = clamp(wet_last_puddle, 0.0, 1.0);
    let damp = mix(rough, min(rough, 0.30), w * 0.88);
    let puddle_w = smoothstep(0.12, 0.85, puddle * (0.35 + 0.65 * w));
    let wet_rough = mix(damp, min(damp, 0.07), puddle_w * w);
    return clamp(wet_rough, 0.04, 0.98);
}
