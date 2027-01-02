@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

// Procedural cloud-layer fallback defaults. The live values are uploaded in
// `FrameUniforms::sky_cloud_a` / `sky_cloud_b` from `CloudSettings::default()`
// in engine_render/src/lighting.rs. Kept here as the documented fallback:
// const CLOUD_COVERAGE: f32 = 0.50;
// const CLOUD_SOFTNESS: f32 = 0.26;
// const CLOUD_ALTITUDE_SCALE: f32 = 1.60;
// const CLOUD_OPACITY: f32 = 0.82;
// const CLOUD_EDGE_WARMTH: f32 = 0.90;
// const CLOUD_HAZE_BAND: f32 = 0.55;
// wind drift: time_s * 0.0035, time_s * 0.0012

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

/// Four-octave FBM of the cloud deck in plane space. Kept as one function so
/// the sun-shift light sample below can reuse the two low octaves only.
fn sky_cloud_density(uv: vec2<f32>) -> f32 {
    var f = sky_noise(uv * 0.55) * 0.50;
    f += sky_noise(uv * 1.35 + vec2<f32>(4.7, 1.3)) * 0.27;
    f += sky_noise(uv * 3.10 + vec2<f32>(9.2, 6.4)) * 0.15;
    f += sky_noise(uv * 6.40) * 0.08;
    return f;
}

/// Low-octave density used for the sun-shifted edge lighting sample.
fn sky_cloud_light_density(uv: vec2<f32>) -> f32 {
    return sky_noise(uv * 0.55) * 0.50
        + sky_noise(uv * 1.35 + vec2<f32>(4.7, 1.3)) * 0.27;
}

/// Procedural broken cloud deck on a plane projected from the view direction.
/// Returns `(coverage, lit_edge, core_thickness)`: coverage is the alpha mask,
/// lit_edge is the warm sun-facing rim weight and core_thickness darkens the
/// shadowed base. Same six noise taps as the previous deck (4 + 2 for the
/// directional derivative), so the per-pixel cost is unchanged.
fn sky_clouds(dir: vec3<f32>, sun: vec3<f32>, time_s: f32, overcast: f32) -> vec3<f32> {
    if (dir.y < 0.03) {
        return vec3<f32>(0.0);
    }
    let drift = vec2<f32>(time_s * u_frame.sky_cloud_b.x, time_s * u_frame.sky_cloud_b.y);
    let plane_uv = dir.xz / (dir.y + 0.08) * u_frame.sky_cloud_a.z + drift;
    let f = sky_cloud_density(plane_uv);
    // Precipitation / rain mode closes the deck in so the monsoon sky reads
    // overcast instead of sunny-with-wisps.
    let coverage = clamp(u_frame.sky_cloud_a.x + overcast * 0.24, 0.05, 0.95);
    let softness = clamp(u_frame.sky_cloud_a.y + overcast * 0.10, 0.05, 0.60);
    let horizon_fade = smoothstep(0.03, 0.20, dir.y);
    let cov = smoothstep(coverage, coverage + softness, f) * horizon_fade;
    // Cheap directional derivative toward the sun gives a brighter lit edge on
    // the sun-facing side; thick cores stay on the shadowed side.
    let f_sun = sky_cloud_light_density(plane_uv - sun.xz * 0.14);
    let lit = clamp(0.55 + (f - f_sun) * 3.4, 0.0, 1.0);
    let core = clamp((f - coverage) / max(softness, 0.05), 0.0, 1.0);
    return vec3<f32>(cov, lit, core);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let world_far = u_frame.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(world_far.xyz / world_far.w - u_frame.cam_pos.xyz);
    let sun = normalize(u_frame.sun_dir.xyz);
    let up = clamp(dir.y, 0.0, 1.0);
    let hour = u_frame.sun_color.w;

    // Sunset/dusk weight mirrors `weather::time_of_day_weights` so the sky, the
    // froxel fog and the grade agree about when golden hour is on.
    let day_sky = smoothstep(7.5, 10.0, hour) * (1.0 - smoothstep(16.5, 19.0, hour));
    let dusk_sky = smoothstep(15.6, 17.4, hour) * (1.0 - smoothstep(19.0, 20.4, hour));

    // v0.2.20: cool blue-slate horizon blend pulled lower (pow 0.42) so street-level
    // sightlines see blue humid sky behind towers instead of a white-grey void.
    let horizon_cool = u_frame.sky_horizon.rgb * vec3<f32>(0.86, 0.96, 1.07);
    var sky = mix(horizon_cool, u_frame.sky_zenith.rgb, pow(up, 0.42));

    // Azimuth agreement with the sun: 1 looking at the sun, 0 away from it.
    let sun_flat = normalize(vec2<f32>(sun.x, sun.z) + vec2<f32>(0.0001, 0.0));
    let dir_flat = normalize(vec2<f32>(dir.x, dir.z) + vec2<f32>(0.0001, 0.0));
    let sun_side = clamp(dot(dir_flat, sun_flat) * 0.5 + 0.5, 0.0, 1.0);

    // v0.3.1 sunset gradient: a warm horizon band under a cool zenith, with a
    // magenta (sun side) -> teal (shadow side) transition at mid elevation.
    let sunset_warm = u_frame.sun_color.rgb * vec3<f32>(1.05, 0.86, 0.72);
    let warm_band = exp(-up * 6.5) * dusk_sky;
    sky = mix(sky, sunset_warm * (0.85 + 0.35 * sun_side), warm_band * 0.62);
    let mid_x = (up - 0.22) / 0.20;
    let mid_band = exp(-mid_x * mid_x) * dusk_sky;
    let transition = mix(vec3<f32>(0.16, 0.38, 0.46), vec3<f32>(0.60, 0.28, 0.42), sun_side);
    sky = mix(sky, transition, mid_band * 0.30);
    // Deepen the cool zenith a touch at dusk so the warm horizon has contrast.
    sky = mix(sky, sky * vec3<f32>(0.88, 0.94, 1.10), dusk_sky * smoothstep(0.45, 1.0, up) * 0.55);

    // v0.2.21: clear midday dome first pulls toward a deeper saturated azure
    // (Watch-Dogs blue) before the cool-blue deepening pass, which is also
    // strengthened, so the zenith reads genuinely blue instead of grey-slate.
    // Both terms stay gated by the same 7.5..10.0 / 16.5..19.0 day window.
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

    // Cloud deck: cool shadow bases (slate/violet from the zenith) with warm,
    // sun-lit rims on the sun-facing edges, composited below the sun disk glow
    // so clouds never wash the sun.
    let precip = clamp(u_frame.sky_zenith.w, 0.0, 1.0);
    let rain = smoothstep(1.5, 2.0, u_frame.weather.x);
    let overcast = clamp(max(precip * 0.6, rain * 0.75), 0.0, 1.0);
    let cl = sky_clouds(dir, sun, u_frame.cam_pos.w, overcast);
    if (cl.x > 0.005) {
        let base_cool = mix(u_frame.sky_zenith.rgb * 0.90, u_frame.sky_horizon.rgb * 0.80, 0.32);
        let dusk_base = mix(base_cool, vec3<f32>(0.17, 0.13, 0.22), dusk_sky * 0.45);
        let shade = dusk_base * (0.72 - 0.30 * cl.z) + vec3<f32>(0.02, 0.025, 0.035);
        let sun_w = clamp(u_frame.sun_dir.w, 0.0, 4.0);
        let sun_lit = u_frame.sun_color.rgb * (0.10 + 0.40 * min(sun_w, 3.0));
        let rim = clamp(cl.y * (1.15 - 0.55 * cl.z), 0.0, 1.2);
        let sun_near = pow(sun_cos, 3.0);
        let warm = sun_lit * u_frame.sky_cloud_b.z * rim * (0.55 + 0.45 * sun_near);
        // Low clouds catch the sunset from underneath near the horizon.
        let under = exp(-up * 3.5) * dusk_sky;
        let cloud_col = shade + warm * (1.0 - 0.35 * overcast)
            + u_frame.sun_color.rgb * under * rim * 0.35;
        let alpha = cl.x * clamp(u_frame.sky_cloud_a.w + overcast * 0.12, 0.0, 1.0);
        sky = mix(sky, cloud_col, alpha);
    }

    // Horizon haze band: humid air pools along the skyline, warm on the sun side
    // and humid blue-slate away from it, matching the far band in the fog pass.
    let haze_band = exp(-up * 12.0);
    let haze_warm = mix(u_frame.sky_horizon.rgb * 1.08, sunset_warm, dusk_sky * 0.55);
    let haze_col = mix(
        haze_warm,
        vec3<f32>(0.30, 0.38, 0.50),
        (1.0 - sun_side) * 0.45 * (1.0 - dusk_sky * 0.5)
    );
    sky = mix(sky, haze_col, clamp(haze_band * u_frame.sky_cloud_b.w * (0.55 + 0.45 * dusk_sky), 0.0, 0.85));

    // Subtle snow/rain haze near horizon
    let haze = exp(-abs(dir.y) * 5.0) * u_frame.sky_zenith.w * 0.35;
    sky = mix(sky, u_frame.sky_horizon.rgb * 1.1, haze);
    let bt = clamp(u_frame.player_foot_r.w, 0.0, 1.0);
    if (bt > 0.01) {
        let lum = dot(sky, vec3<f32>(0.299, 0.587, 0.114));
        sky = mix(sky, vec3<f32>(lum), 0.50 * bt);
    }
    return vec4<f32>(sky, 1.0);
}
