@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    out.clip_pos = vec4<f32>(pos[vid], 0.99999, 1.0);
    out.ndc = pos[vid];
    return out;
}

fn sky_hash(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn sky_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(sky_hash(i), sky_hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(sky_hash(i + vec2<f32>(0.0, 1.0)), sky_hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y
    );
}

/// v0.2.20 (W2) broken stratocumulus deck projected onto a 1.8 km cloud plane:
/// 4-octave FBM with slow wind drift, grey-blue shaded bases and warm sunlit
/// edges. Breaks the featureless flat grey sky seen in v0.2.19 street frames.
fn sky_clouds(dir: vec3<f32>, sun: vec3<f32>, time_s: f32) -> vec2<f32> {
    if (dir.y < 0.045) {
        return vec2<f32>(0.0);
    }
    let plane_uv = dir.xz / (dir.y + 0.08) * 1.6 + vec2<f32>(time_s * 0.0035, time_s * 0.0012);
    var f = sky_noise(plane_uv * 0.55) * 0.52;
    f += sky_noise(plane_uv * 1.35 + vec2<f32>(4.7, 1.3)) * 0.27;
    f += sky_noise(plane_uv * 3.1 + vec2<f32>(9.2, 6.4)) * 0.14;
    f += sky_noise(plane_uv * 6.4) * 0.07;
    let cov = smoothstep(0.48, 0.76, f) * smoothstep(0.045, 0.22, dir.y);
    // Cheap directional derivative toward the sun gives a brighter lit edge.
    let f_sun = sky_noise((plane_uv - sun.xz * 0.14) * 0.55) * 0.52
        + sky_noise((plane_uv - sun.xz * 0.14) * 1.35 + vec2<f32>(4.7, 1.3)) * 0.27;
    let lit = clamp(0.58 + (f - f_sun) * 3.2, 0.30, 1.05);
    return vec2<f32>(cov, lit);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let world_far = u_frame.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(world_far.xyz / world_far.w - u_frame.cam_pos.xyz);
    let sun = normalize(u_frame.sun_dir.xyz);
    let up = clamp(dir.y, 0.0, 1.0);

    // v0.2.20: cool blue-slate horizon blend pulled lower (pow 0.42) so street-level
    // sightlines see blue humid sky behind towers instead of a white-grey void.
    let horizon_cool = u_frame.sky_horizon.rgb * vec3<f32>(0.86, 0.96, 1.07);
    var sky = mix(horizon_cool, u_frame.sky_zenith.rgb, pow(up, 0.42));
    // v0.2.21: clear midday dome first pulls toward a deeper saturated azure
    // (Watch-Dogs blue) before the cool-blue deepening pass, which is also
    // strengthened, so the zenith reads genuinely blue instead of grey-slate.
    // Both terms stay gated by the same 7.5..10.0 / 16.5..19.0 day window.
    let day_sky = smoothstep(7.5, 10.0, u_frame.sun_color.w) * (1.0 - smoothstep(16.5, 19.0, u_frame.sun_color.w));
    let zenith_w = day_sky * smoothstep(0.30, 0.92, up);
    sky = mix(sky, vec3<f32>(0.20, 0.46, 0.95), zenith_w * 0.30);
    sky = mix(sky, sky * vec3<f32>(0.80, 0.97, 1.22), day_sky * smoothstep(0.05, 0.65, up));
    let sun_cos = max(dot(dir, sun), 0.0);
    let mie = pow(sun_cos, 18.0) * 0.45 + pow(sun_cos, 600.0) * 8.0;
    sky += u_frame.sun_color.rgb * mie * max(u_frame.sun_dir.w * 0.25, 0.05);

    // Sun disk: a warm, low-sun core with a tight glow, written in HDR so the
    // existing bloom/streak chain picks it up without a dedicated pass. The gain
    // comes from the time-of-day grade preset (0 at night) and grows as the sun
    // drops toward the skyline, which is what makes the sunset shot read. The
    // broad halo stays a sunset-only term so a high sun is a small hard disk
    // instead of a white blob.
    let low = 1.0 - clamp(sun.y * 2.5, 0.0, 1.0);
    let disk = smoothstep(0.99972, 0.99993, sun_cos);
    let halo = pow(sun_cos, 700.0) * 1.4 + pow(sun_cos, 60.0) * 0.10 * low;
    let disk_gain = clamp(u_frame.grade_highlights.w, 0.0, 1.0) * (2.0 + 3.2 * low)
        * clamp(u_frame.sun_dir.w, 0.0, 4.0);
    sky += u_frame.sun_color.rgb * (disk * disk_gain + halo * disk_gain * 0.30);

    // v0.2.20 cloud deck composited below sun disk glow so clouds never wash the sun.
    let cl = sky_clouds(dir, sun, u_frame.cam_pos.w);
    if (cl.x > 0.005) {
        let cloud_base = mix(u_frame.sky_horizon.rgb * 0.86, u_frame.sky_zenith.rgb * 0.55 + vec3<f32>(0.24), 0.45);
        let cloud_lit = u_frame.sun_color.rgb * (0.35 + 0.45 * clamp(u_frame.sun_dir.w, 0.0, 1.5)) * cl.y;
        // v0.2.21: sunlit edges read brighter so the deck keeps contrast against
        // the newly saturated azure dome instead of merging into it.
        let cloud_col = cloud_base * (0.55 + 0.35 * cl.y) + cloud_lit * 0.58;
        sky = mix(sky, cloud_col, cl.x * 0.78);
    }

    // Subtle snow-storm haze near horizon
    let haze = exp(-abs(dir.y) * 5.0) * u_frame.sky_zenith.w * 0.35;
    sky = mix(sky, u_frame.sky_horizon.rgb * 1.1, haze);
    let bt = clamp(u_frame.player_foot_r.w, 0.0, 1.0);
    if (bt > 0.01) {
        let lum = dot(sky, vec3<f32>(0.299, 0.587, 0.114));
        sky = mix(sky, vec3<f32>(lum), 0.50 * bt);
    }
    return vec4<f32>(sky, 1.0);
}
