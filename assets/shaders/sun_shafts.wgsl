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
    // Nothing to scatter when the sun itself is off screen.
    if (sun_uv.x < 0.0 || sun_uv.x > 1.0 || sun_uv.y < 0.0 || sun_uv.y > 1.0) {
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
    let halo = exp(-radial * 4.5);
    if (halo < 0.004) {
        return vec4<f32>(0.0);
    }

    // March toward the sun. Each tap asks whether the path there still sees sky:
    // a tower that crosses it cuts the streak behind, which is the shaft read. Using
    // the sky test instead of a depth comparison keeps the result stable at the
    // silhouettes, where a per-pixel depth reference would band.
    var open = 0.0;
    for (var i = 0u; i < steps; i++) {
        let t = (f32(i) + 0.5) / f32(steps);
        let suv = clamp(mix(uv, sun_uv, t * 0.75), vec2<f32>(0.0), vec2<f32>(1.0));
        // Depth textures cannot be sampled with a level, so this is a nearest load;
        // the shafts are quarter-res and soft, so nearest costs nothing visible.
        let sp = clamp(vec2<i32>(suv * dims), vec2<i32>(0), vec2<i32>(dims) - 1);
        let sd = textureLoad(t_depth, sp, 0);
        open += select(0.0, 1.0, sd >= 0.9995);
    }
    let visible = open / f32(steps);

    // Haze thickness along the view ray: near ground stays clean, mid/far air
    // carries the streak. `fog_params.x` is the time-of-day extinction. The far-air
    // gate keeps the shaft off the foreground pavement and off nearby walls, which
    // is what made the first version read as a milk veil.
    let haze = 1.0 - exp(-z_p * u_frame.fog_params.x * 1.6);
    let far_air = smoothstep(60.0, 220.0, z_p);
    let mask = min(pow(visible, 2.2) * halo * haze * far_air * gain, 0.18);
    if (mask < 0.001) {
        return vec4<f32>(0.0);
    }

    // Warm shaft near the sun, cool once it has fanned out across the frame.
    let tint = mix(u_frame.fog_color.rgb, u_frame.sun_color.rgb, halo);
    let strength = 1.1 * clamp(u_frame.sun_dir.w, 0.0, 4.0);
    return vec4<f32>(tint * mask * strength, mask);
}
