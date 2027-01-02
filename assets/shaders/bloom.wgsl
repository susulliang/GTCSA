@group(0) @binding(0) var t_src: texture_2d<f32>;
@group(0) @binding(1) var s_linear: sampler;
@group(0) @binding(2) var<uniform> u_frame: FrameUniforms;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    out.clip_pos = vec4<f32>(pos[vid], 0.0, 1.0);
    out.uv = vec2<f32>(pos[vid].x * 0.5 + 0.5, 0.5 - pos[vid].y * 0.5);
    return out;
}

// Soft-knee prefilter calibrated for the sunset HDR range: only genuinely hot
// pixels (lamps, neon tubes, the sun disc) bloom, not lit facades. The knee
// spreads the transition over [THRESHOLD - KNEE, THRESHOLD + KNEE] so there is
// no visible step where bloom turns on.
const BLOOM_THRESHOLD: f32 = 1.05;
const BLOOM_KNEE: f32 = 0.50;
// Firefly guard: clamp a single sample's radiance before the Karis average so
// one stray ultra-bright pixel cannot dominate its 2x2 neighbourhood.
const BLOOM_MAX_SAMPLE: f32 = 8.0;

fn bloom_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn karis_weight(c: vec3<f32>) -> f32 {
    let l = bloom_luma(c);
    return 1.0 / (1.0 + l);
}

fn soft_threshold(c: vec3<f32>) -> vec3<f32> {
    let clamped = max(c, vec3<f32>(0.0));
    let br = bloom_luma(clamped);
    let soft = clamp(br - BLOOM_THRESHOLD + BLOOM_KNEE, 0.0, 2.0 * BLOOM_KNEE);
    let knee_term = soft * soft / (4.0 * BLOOM_KNEE + 0.0001);
    let contrib = max(knee_term, br - BLOOM_THRESHOLD) / max(br, 0.0001);
    return clamped * max(contrib, 0.0);
}

fn tap(uv: vec2<f32>, off: vec2<f32>, texel: vec2<f32>) -> vec3<f32> {
    let suv = clamp(uv + off * texel, vec2<f32>(0.001), vec2<f32>(0.999));
    return textureSampleLevel(t_src, s_linear, suv, 0.0).rgb;
}

@fragment
fn fs_downsample_karis(in: VsOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(t_src));
    let cap = vec3<f32>(BLOOM_MAX_SAMPLE);
    let a = min(soft_threshold(tap(in.uv, vec2<f32>(-1.0, -1.0), texel)), cap);
    let b = min(soft_threshold(tap(in.uv, vec2<f32>( 1.0, -1.0), texel)), cap);
    let c = min(soft_threshold(tap(in.uv, vec2<f32>(-1.0,  1.0), texel)), cap);
    let d = min(soft_threshold(tap(in.uv, vec2<f32>( 1.0,  1.0), texel)), cap);
    let e = min(soft_threshold(tap(in.uv, vec2<f32>( 0.0,  0.0), texel)), cap);

    // Karis average: luminance-weighted 2x2 resolve suppresses fireflies and
    // keeps small hot lamps from flickering as the camera moves.
    let wa = karis_weight(a);
    let wb = karis_weight(b);
    let wc = karis_weight(c);
    let wd = karis_weight(d);
    let we = karis_weight(e) * 2.0;
    let sum = (a * wa + b * wb + c * wc + d * wd + e * we) / (wa + wb + wc + wd + we);
    return vec4<f32>(min(sum, vec3<f32>(12.0)), 1.0);
}

@fragment
fn fs_downsample(in: VsOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(t_src));
    let e = tap(in.uv, vec2<f32>( 0.0,  0.0), texel) * 0.25;
    let a = tap(in.uv, vec2<f32>(-1.0, -1.0), texel) * 0.125;
    let b = tap(in.uv, vec2<f32>( 1.0, -1.0), texel) * 0.125;
    let c = tap(in.uv, vec2<f32>(-1.0,  1.0), texel) * 0.125;
    let d = tap(in.uv, vec2<f32>( 1.0,  1.0), texel) * 0.125;
    let f = tap(in.uv, vec2<f32>(-2.0,  0.0), texel) * 0.0625;
    let g = tap(in.uv, vec2<f32>( 2.0,  0.0), texel) * 0.0625;
    let h = tap(in.uv, vec2<f32>( 0.0, -2.0), texel) * 0.0625;
    let i = tap(in.uv, vec2<f32>( 0.0,  2.0), texel) * 0.0625;
    return vec4<f32>(e + a + b + c + d + f + g + h + i, 1.0);
}

@fragment
fn fs_upsample(in: VsOut) -> @location(0) vec4<f32> {
    // Ultra increases the tent spread for a wider, softer neon glow.
    let spread = 1.15 + 0.35 * clamp(u_frame.quality1.x, 0.0, 1.0);
    let texel = 1.0 / vec2<f32>(textureDimensions(t_src)) * spread;
    var acc = vec3<f32>(0.0);
    acc += tap(in.uv, vec2<f32>(-1.0, -1.0), texel) * 1.0;
    acc += tap(in.uv, vec2<f32>( 0.0, -1.0), texel) * 2.0;
    acc += tap(in.uv, vec2<f32>( 1.0, -1.0), texel) * 1.0;
    acc += tap(in.uv, vec2<f32>(-1.0,  0.0), texel) * 2.0;
    acc += tap(in.uv, vec2<f32>( 0.0,  0.0), texel) * 4.0;
    acc += tap(in.uv, vec2<f32>( 1.0,  0.0), texel) * 2.0;
    acc += tap(in.uv, vec2<f32>(-1.0,  1.0), texel) * 1.0;
    acc += tap(in.uv, vec2<f32>( 0.0,  1.0), texel) * 2.0;
    acc += tap(in.uv, vec2<f32>( 1.0,  1.0), texel) * 1.0;
    return vec4<f32>((acc / 16.0) * 0.72, 1.0);
}

/// Wide horizontal tap chain over the resolved bloom chain: cheap anamorphic
/// streak that reads as wet neon smearing across the lens.
@fragment
fn fs_streak(in: VsOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(t_src));
    var acc = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var i = -5; i <= 5; i++) {
        let fi = f32(i);
        let w = exp(-fi * fi * 0.06);
        acc += tap(in.uv, vec2<f32>(fi * 6.0, 0.0), texel * vec2<f32>(1.0, 0.35)) * w;
        wsum += w;
    }
    return vec4<f32>(acc / max(wsum, 0.0001), 1.0);
}
