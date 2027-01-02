@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var t_depth: texture_depth_2d;

// Quarter-res screen-space sun shafts.
//
// The froxel pass integrates haze but can only shadow-test against the CSM
// cascades, whose radii stop at 95 m; the CBD towers that make a sunset shaft are
// 150-300 m away, so the light between them can never be occluded there. This pass
// instead walks the depth buffer toward the sun's screen position: a tower that
// crosses the path darkens the streak behind it, which is exactly the "light
// shafts between the towers" read, at 1/16 of the pixel count of the frame.
//
// Output is premultiplied shaft radiance in rgb; alpha is the usable mask so the
// composite can add it before tonemapping without touching the HUD.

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

fn shaft_hash(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn shaft_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(shaft_hash(i), shaft_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(shaft_hash(i + vec2<f32>(0.0, 1.0)), shaft_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

/// World-space distance from the camera to the scene surface under `uv`.
fn surface_distance(uv: vec2<f32>, depth: f32) -> f32 {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let w = u_frame.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
    return length(w.xyz / max(w.w, 0.0001) - u_frame.cam_pos.xyz);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // `csm_params.w` is the pass's spare slot and carries the tap count, so the
    // preset can switch shafts off without changing the pipeline.
    let steps = u32(clamp(u_frame.csm_params.w, 0.0, 32.0));
    if (steps < 2u) {
        return vec4<f32>(0.0);
    }
    // The shaft gain doubles as the on/off switch: the night preset zeroes it.
    let gain = clamp(u_frame.grade_highlights.w, 0.0, 1.0);
    if (gain < 0.001) {
        return vec4<f32>(0.0);
    }

    let sun_dir = normalize(u_frame.sun_dir.xyz);
    let far_pt = u_frame.cam_pos.xyz + sun_dir * 12000.0;
    let clip = u_frame.view_proj * vec4<f32>(far_pt, 1.0);
    if (clip.w <= 0.0) {
        return vec4<f32>(0.0);
    }
    let sun_uv = vec2<f32>(0.5 * clip.x / clip.w + 0.5, 0.5 - 0.5 * clip.y / clip.w);
    // Allow a margin around the frame so a sun just above the skyline still
    // throws readable shafts down the street; the radial falloff takes care of
    // the fade when the disc is far off screen.
    if (sun_uv.x < -0.35 || sun_uv.x > 1.35 || sun_uv.y < -0.35 || sun_uv.y > 1.35) {
        return vec4<f32>(0.0);
    }

    let dims = vec2<f32>(textureDimensions(t_depth));
    let uv = clamp(in.uv, vec2<f32>(0.001), vec2<f32>(0.999));
    let px = clamp(vec2<i32>(uv * dims), vec2<i32>(0), vec2<i32>(dims) - 1);
    let depth = textureLoad(t_depth, px, 0);
    let z_p = surface_distance(uv, depth);

    // Radial falloff around the sun disc, in aspect-corrected screen space. It has
    // to fall off fast: a wide falloff turns the whole sky into a milk veil, while
    // the streaks themselves live close to the disc.
    let aspect = dims.x / max(dims.y, 1.0);
    let radial = length((uv - sun_uv) * vec2<f32>(aspect, 1.0));
    let halo = exp(-radial * 3.6);
    if (halo < 0.004) {
        return vec4<f32>(0.0);
    }

    // March toward the sun. Each tap asks whether the path there still sees sky:
    // a tower that crosses it cuts the streak behind, which is the shaft read.
    // A per-pixel jitter turns the quarter-res taps into a smooth gradient after
    // the composite's bilinear fetch instead of stair-stepped bands.
    let jitter = shaft_hash(in.clip_pos.xy * 0.5 + vec2<f32>(u_frame.cam_pos.w * 17.3, 0.0));
    var open = 0.0;
    for (var i = 0u; i < steps; i++) {
        let t = (f32(i) + jitter) / f32(steps);
        let suv = clamp(mix(uv, sun_uv, t), vec2<f32>(0.0), vec2<f32>(1.0));
        // Depth textures cannot be sampled with a level, so this is a nearest load;
        // the shafts are quarter-res and soft, so nearest costs nothing visible.
        let sp = clamp(vec2<i32>(suv * dims), vec2<i32>(0), vec2<i32>(dims) - 1);
        let sd = textureLoad(t_depth, sp, 0);
        // Depth-aware soft silhouette: sky taps stay open, geometry blocks, and
        // the smooth threshold keeps tower edges from banding.
        open += smoothstep(0.9993, 0.99985, sd);
    }
    let visible = open / f32(steps);

    // Haze thickness along the view ray: near ground stays clean, mid/far air
    // carries the streak. `fog_params.x` is the time-of-day extinction. The far-air
    // gate keeps the shaft off the foreground pavement and off nearby walls, which
    // is what made the first version read as a milk veil.
    let haze = 1.0 - exp(-z_p * u_frame.fog_params.x * 1.9);
    let far_air = smoothstep(45.0, 190.0, z_p);
    // Subtle drifting dust: two value-noise octaves at quarter res break the
    // shafts into volumetric streaks instead of flat cones.
    let dust_uv = uv * vec2<f32>(aspect, 1.0) * vec2<f32>(4.5, 3.5)
        + vec2<f32>(u_frame.cam_pos.w * 0.012, u_frame.cam_pos.w * 0.005);
    let dust = 0.74 + 0.26 * (
        shaft_noise(dust_uv) * 0.62 + shaft_noise(dust_uv * 2.17 + vec2<f32>(5.3, 1.7)) * 0.38
    );
    let mask = min(pow(visible, 1.7) * halo * haze * far_air * dust * gain, 0.30);
    if (mask < 0.001) {
        return vec4<f32>(0.0);
    }

    // Warm sunset tint near the disc, fanning out into the cool shadow haze.
    let warm_sun = mix(u_frame.fog_color.rgb, u_frame.sun_color.rgb, 0.55);
    let tint = mix(u_frame.fog_shadow.rgb, warm_sun, 0.30 + 0.70 * halo);
    let strength = 1.55 * clamp(u_frame.sun_dir.w, 0.0, 4.0);
    return vec4<f32>(tint * mask * strength, mask);
}
