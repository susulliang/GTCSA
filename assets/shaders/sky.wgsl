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

fn sky_hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.025);
    return (1.0 - g2) / (4.0 * 3.14159265 * denom * sqrt(denom));
}

/// Six-octave rotated and domain-warped FBM of the main cloud deck in plane
/// space. Rotation breaks up axis-aligned grid artifacts and the gentle warp
/// forms sweeping river-basin cloud bands. Normalized to match the 0.50
/// coverage default from `CloudSettings::default()`.
fn sky_cloud_density(uv: vec2<f32>) -> f32 {
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    let warp = vec2<f32>(
        sky_noise(uv * 0.28 + vec2<f32>(1.7, 9.2)),
        sky_noise(uv * 0.28 + vec2<f32>(8.3, 2.8))
    ) - vec2<f32>(0.5);
    var p = uv * 0.55 + warp * 0.65;
    var f = 0.0;
    var amp = 0.44;
    for (var i = 0; i < 6; i++) {
        f += sky_noise(p) * amp;
        p = rot * p * 2.08 + vec2<f32>(4.7, 1.3);
        amp *= 0.52;
    }
    // Geometric sum: 0.44 * (1 - 0.52^6) / (1 - 0.52) = 0.89854.
    return f / 0.89854;
}

/// Mid-octave density used for two-tap sun-direction optical depth sampling.
fn sky_cloud_light_density(uv: vec2<f32>) -> f32 {
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var p = uv * 0.55;
    var f = sky_noise(p) * 0.50;
    p = rot * p * 2.12 + vec2<f32>(4.7, 1.3);
    f += sky_noise(p) * 0.29;
    p = rot * p * 2.08 + vec2<f32>(9.2, 6.4);
    f += sky_noise(p) * 0.21;
    return f;
}

/// High-altitude anisotropic FBM for wispy cirrus streaks drifting above the
/// main cumulus/stratocumulus deck.
fn sky_cirrus_density(uv: vec2<f32>) -> f32 {
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    var p = vec2<f32>(uv.x * 0.85, uv.y * 2.35);
    var f = sky_noise(p) * 0.54;
    p = rot * p * 2.18 + vec2<f32>(3.1, 7.4);
    f += sky_noise(p) * 0.29;
    p = rot * p * 2.05 + vec2<f32>(11.2, 2.7);
    f += sky_noise(p) * 0.17;
    return f;
}

/// Procedural layered cloud deck projected onto a curved dome plane.
/// Returns `(main_coverage, lit_edge, core_thickness, cirrus_coverage)`:
/// - `main_coverage`: alpha mask of the primary lower deck
/// - `lit_edge`: Beer-powder + directional slope weight facing the sun
/// - `core_thickness`: optical core weight for shadow-base sculpting
/// - `cirrus_coverage`: high-altitude wispy veil that catches alpenglow
fn sky_clouds(dir: vec3<f32>, sun: vec3<f32>, time_s: f32, overcast: f32) -> vec4<f32> {
    if (dir.y < 0.025) {
        return vec4<f32>(0.0);
    }
    let drift = vec2<f32>(time_s * u_frame.sky_cloud_b.x, time_s * u_frame.sky_cloud_b.y);
    let plane_uv = dir.xz / (dir.y + 0.085) * u_frame.sky_cloud_a.z + drift;
    let f = sky_cloud_density(plane_uv);

    // Precipitation / rain mode closes the deck in so the monsoon sky reads
    // overcast instead of sunny-with-wisps.
    let coverage = clamp(u_frame.sky_cloud_a.x + overcast * 0.24, 0.05, 0.95);
    let softness = clamp(u_frame.sky_cloud_a.y + overcast * 0.10, 0.05, 0.60);
    let horizon_fade = smoothstep(0.025, 0.22, dir.y);
    let cov = smoothstep(coverage, coverage + softness, f) * horizon_fade;

    // Two-tap directional march toward the sun gives self-shadowed cloud cores
    // and crisp forward-facing sunlit rims.
    let sun_dir_xz = sun.xz;
    let f_sun_near = sky_cloud_light_density(plane_uv + sun_dir_xz * 0.09);
    let f_sun_far = sky_cloud_light_density(plane_uv + sun_dir_xz * 0.24);
    let sun_occ = clamp((f_sun_near * 0.62 + f_sun_far * 0.38) - coverage * 0.80, 0.0, 0.65);
    let beer_trans = exp(-sun_occ * 3.6);
    let lit_slope = clamp(0.52 + (f - f_sun_near) * 3.2, 0.0, 1.0);
    let lit = clamp(mix(lit_slope, beer_trans, 0.45), 0.0, 1.0);
    let core = clamp((f - coverage) / max(softness * 1.15, 0.05), 0.0, 1.0);

    // Secondary high-altitude wispy layer drifts slower for parallax depth.
    let cirrus_drift = drift * 0.45 + vec2<f32>(time_s * 0.0007, -time_s * 0.0004);
    let cirrus_uv = dir.xz / (dir.y + 0.16) * (u_frame.sky_cloud_a.z * 0.68) + cirrus_drift;
    let c_raw = sky_cirrus_density(cirrus_uv);
    let cirrus = smoothstep(0.56 - overcast * 0.08, 0.86, c_raw)
        * smoothstep(0.04, 0.28, dir.y)
        * 0.48;

    return vec4<f32>(cov, lit, core, cirrus);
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
    let night_sky = clamp(
        (1.0 - smoothstep(5.0, 7.5, hour)) + smoothstep(19.0, 21.0, hour),
        0.0,
        1.0
    );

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
    let sun_cos_raw = dot(dir, sun);
    let sun_cos = max(sun_cos_raw, 0.0);
    let mie = pow(sun_cos, 18.0) * 0.45 + pow(sun_cos, 600.0) * 8.0;
    sky += u_frame.sun_color.rgb * mie * max(u_frame.sun_dir.w * 0.25, 0.05) * (1.0 - 0.85 * night_sky);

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

    // Layered cloud deck with calibrated brightness, Henyey-Greenstein golden-
    // hour silver lining along thin sunlit edges, warm sunset undersides, and a
    // smooth transition to cool slate-indigo at night (TOD 03:00).
    let precip = clamp(u_frame.sky_zenith.w, 0.0, 1.0);
    let rain = smoothstep(1.5, 2.0, u_frame.weather.x);
    let overcast = clamp(max(precip * 0.6, rain * 0.75), 0.0, 1.0);
    let cl = sky_clouds(dir, sun, u_frame.cam_pos.w, overcast);
    let sun_w = clamp(u_frame.sun_dir.w, 0.0, 4.0);
    // Soft roll-off prevents midday high sun from blowing clouds out to flat white.
    let sun_energy = sun_w / (1.0 + 0.55 * sun_w);
    let sun_tint = mix(u_frame.sun_color.rgb, vec3<f32>(0.34, 0.44, 0.68), night_sky * 0.85);
    let hg_broad = sky_hg_phase(sun_cos_raw, 0.42);
    let hg_tight = sky_hg_phase(sun_cos_raw, 0.76);
    let hg_mix = clamp((hg_broad * 0.45 + hg_tight * 0.55) * 0.48, 0.0, 1.15);

    var main_alpha = 0.0;
    if (cl.x > 0.005) {
        let base_cool = mix(u_frame.sky_zenith.rgb * 0.72, u_frame.sky_horizon.rgb * 0.68, 0.36);
        let dusk_base = mix(base_cool, vec3<f32>(0.15, 0.13, 0.24), dusk_sky * 0.52);
        let night_base = mix(dusk_base, vec3<f32>(0.032, 0.044, 0.088), night_sky * 0.78);
        let shade = night_base * (0.76 - 0.32 * cl.z) + vec3<f32>(0.012, 0.016, 0.028);

        // Sculpted diffuse sunlit body: darker thick cores, brighter thin crowns.
        let diffuse_gain = sun_energy
            * (0.24 + 0.28 * cl.y)
            * (1.0 - 0.42 * cl.z)
            * (1.0 - 0.28 * overcast)
            * (1.0 - 0.84 * night_sky);
        let diffuse = sun_tint * diffuse_gain;

        // Forward-scattered silver lining concentrated on thin sunlit fringes.
        let edge_trans = exp(-cl.z * 2.1) * (0.28 + 0.72 * cl.y);
        let golden_boost = 0.45 + 0.85 * dusk_sky;
        let silver = sun_tint
            * sun_energy
            * hg_mix
            * edge_trans
            * u_frame.sky_cloud_b.z
            * golden_boost
            * 0.55
            * (1.0 - 0.55 * overcast)
            * (1.0 - 0.82 * night_sky);

        // Warm sunset undersides along the horizon transitioning to cool slate-indigo at night.
        let under_geom = exp(-up * 3.8) * (0.35 + 0.65 * (1.0 - cl.z * 0.55));
        let under_sunset = mix(u_frame.sun_color.rgb, vec3<f32>(0.96, 0.50, 0.28), 0.35)
            * (0.48 + 0.52 * sun_side);
        let under_night = vec3<f32>(0.045, 0.062, 0.125);
        let underside = under_sunset * under_geom * dusk_sky * (0.45 + 0.55 * cl.y) * 0.44 * (1.0 - 0.40 * overcast)
            + under_night * under_geom * night_sky * 0.55;

        let cloud_col = shade + diffuse + silver + underside;
        main_alpha = cl.x * clamp(u_frame.sky_cloud_a.w + overcast * 0.12, 0.0, 1.0);
        sky = mix(sky, cloud_col, main_alpha);
    }

    // High-altitude wispy cirrus veil: catches delicate alpenglow at dusk and
    // stays whisper-thin indigo at night.
    if (cl.w > 0.005) {
        let cirrus_day = mix(u_frame.sky_zenith.rgb * 0.88, sun_tint * 0.68, 0.42);
        let cirrus_dusk = mix(cirrus_day, vec3<f32>(0.92, 0.56, 0.46), dusk_sky * 0.58);
        let cirrus_base = mix(cirrus_dusk, vec3<f32>(0.055, 0.075, 0.135), night_sky * 0.85);
        let cirrus_silver = sun_tint * sun_energy * hg_mix * 0.28 * u_frame.sky_cloud_b.z * (1.0 - 0.82 * night_sky);
        let cirrus_alpha = cl.w * (1.0 - main_alpha * 0.75) * (0.55 + 0.45 * (1.0 - overcast));
        sky = mix(sky, cirrus_base + cirrus_silver, clamp(cirrus_alpha, 0.0, 0.52));
    }

    // Horizon basin haze band: two-scale humid air pools along the Chongqing
    // skyline so distant towers and cloud edges dissolve cleanly into the mist.
    let haze_tight = exp(-up * 13.5);
    let haze_basin = exp(-up * 5.2) * 0.32;
    let haze_band = clamp(haze_tight + haze_basin, 0.0, 1.0);
    let haze_warm = mix(u_frame.sky_horizon.rgb * 1.04, sunset_warm * 0.92, dusk_sky * 0.58);
    let haze_cool = mix(vec3<f32>(0.28, 0.36, 0.48), vec3<f32>(0.045, 0.065, 0.125), night_sky * 0.88);
    let haze_col_base = mix(
        haze_warm,
        haze_cool,
        (1.0 - sun_side) * 0.45 * (1.0 - dusk_sky * 0.45)
    );
    let haze_col = mix(haze_col_base, haze_cool, night_sky * 0.65);
    let haze_strength = u_frame.sky_cloud_b.w * (0.55 + 0.45 * dusk_sky);
    sky = mix(sky, haze_col, clamp(haze_band * haze_strength, 0.0, 0.88));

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
