struct SnowParticle {
    pos: vec4<f32>, // xyz = world pos, w = size
    vel: vec4<f32>, // xyz = velocity, w = seed
};

@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var<storage, read_write> b_particles: array<SnowParticle>;
@group(0) @binding(2) var t_roof_height: texture_2d<f32>;
@group(0) @binding(3) var s_linear: sampler;
@group(0) @binding(4) var<storage, read> b_particles_ro: array<SnowParticle>;

// Splash-ring predicate for the monsoon regime. Mirrored verbatim in `vs_main`
// so the compute pass and the vertex shader agree on which particles are ground
// ripples (mode > 1.5) instead of falling streaks. Snow never takes this path.
fn is_rain_splash(seed: f32) -> bool {
    return fract(seed * 0.371) < 0.22;
}

// Shared ripple phase for a splash particle: [0, 1) expands the ring and fades
// it out. The cell index (`floor` of the same expression) re-rolls the splash
// position once per cycle.
fn rain_splash_clock(seed: f32, t: f32) -> f32 {
    return t * 1.35 + seed * 5.7;
}

// The same particle buffer drives both regimes: slow drifting snowflakes and
// fast, wind-slanted monsoon rain streaks plus ground splash rings
// (u_frame.weather.x selects the mode).
@compute @workgroup_size(64)
fn cs_update(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&b_particles)) {
        return;
    }
    var p = b_particles[idx];
    let dt = 0.016;
    let mode = u_frame.weather.x;
    if (mode > 1.5 && is_rain_splash(p.vel.w)) {
        // Splash rings: no fall, just a pseudo-random ground anchor near the
        // camera that jumps to a new cell every ripple cycle. The ground height
        // is the tracked player ground when the body is active, otherwise the
        // first-person capture camera's eye height above the pavement.
        let seed = p.vel.w;
        let clock = rain_splash_clock(seed, u_frame.cam_pos.w);
        let cycle = floor(clock);
        let r1 = fract(sin(seed * 12.9898 + cycle * 78.233) * 43758.5453);
        let r2 = fract(sin(seed * 4.1414 + cycle * 27.619) * 24634.6345);
        let ground_y = select(
            u_frame.cam_pos.y - 1.70,
            u_frame.player_foot_l.w,
            u_frame.player_shadow_a.w > 0.5,
        );
        let radius = 11.0;
        p.pos = vec4<f32>(
            u_frame.cam_pos.x + (r1 - 0.5) * radius * 2.0,
            ground_y + 0.015,
            u_frame.cam_pos.z + (r2 - 0.5) * radius * 2.0,
            p.pos.w,
        );
        b_particles[idx] = p;
        return;
    }
    var wind = vec3<f32>(1.8 * u_frame.sky_zenith.w, -3.2 - 1.5 * u_frame.sky_zenith.w, 0.8);
    if (mode > 1.5) {
        // HK monsoon: ~16 m/s fall speed plus a strong lateral gust.
        wind = vec3<f32>(u_frame.weather.z, -16.0, u_frame.weather.z * 0.28);
    } else {
        let sway = vec3<f32>(sin(u_frame.cam_pos.w * 1.7 + p.vel.w), 0.0, cos(u_frame.cam_pos.w * 1.3 + p.vel.w)) * 0.6;
        wind += sway;
    }
    p.pos = vec4<f32>(p.pos.xyz + wind * dt, p.pos.w);

    // Respawn around the camera: snow drifts from high above, rain starts closer so
    // the streaks are dense inside the flashlight beam.
    let rel = p.pos.xyz - u_frame.cam_pos.xyz;
    let radius = select(26.0, 16.0, mode > 1.5);
    let top = select(14.0, 8.0, mode > 1.5);
    if (rel.y < -8.0 || abs(rel.x) > radius || abs(rel.z) > radius) {
        p.pos.x = u_frame.cam_pos.x + (fract(sin(p.vel.w + u_frame.cam_pos.w) * 43758.5) - 0.5) * radius * 1.8;
        p.pos.z = u_frame.cam_pos.z + (fract(cos(p.vel.w * 1.3 + u_frame.cam_pos.w) * 23421.7) - 0.5) * radius * 1.8;
        p.pos.y = u_frame.cam_pos.y + top + fract(p.vel.w * 0.13) * 8.0;
    }
    b_particles[idx] = p;
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) mode: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    let p = b_particles_ro[iid];
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let c = corners[vid];
    let mode = u_frame.weather.x;
    let splash = mode > 1.5 && is_rain_splash(p.vel.w);

    // Cull indoors using roof heightmap
    let map_uv = (p.pos.xz + vec2<f32>(64.0, 64.0)) / 128.0;
    let roof_y = textureSampleLevel(t_roof_height, s_linear, map_uv, 0.0).r;
    let indoor_cull = step(roof_y, p.pos.y - 0.2);

    let cam_right = vec3<f32>(u_frame.view[0][0], u_frame.view[1][0], u_frame.view[2][0]);
    var wp: vec3<f32>;
    var alpha: f32;
    var out_mode = mode;
    if (splash) {
        // Ground splash ring: a flat quad in the XZ plane expanding with phase.
        let phase = fract(rain_splash_clock(p.vel.w, u_frame.cam_pos.w));
        let r = mix(0.06, 0.46, phase);
        wp = p.pos.xyz + vec3<f32>(c.x * r, 0.0, c.y * r);
        alpha = indoor_cull * clamp(u_frame.weather.y, 0.0, 1.0) * (1.0 - phase) * 0.95;
        out_mode = 3.0;
    } else if (mode > 1.5) {
        // Rain: a thin world-oriented streak along the slanted fall direction. The
        // width is expanded along the view-facing perpendicular so it never vanishes.
        let slant = normalize(vec3<f32>(u_frame.weather.z, -9.0, u_frame.weather.z * 0.3));
        var side = cross(slant, normalize(u_frame.cam_pos.xyz - p.pos.xyz));
        if (length(side) < 1e-4) {
            side = cross(slant, vec3<f32>(0.0, 1.0, 0.0));
        }
        side = normalize(side);
        let streak_len = 0.55 + p.pos.w * 7.0;
        wp = p.pos.xyz + side * (c.x * 0.018) + slant * (c.y * streak_len * 0.5);
        alpha = indoor_cull * clamp(u_frame.weather.y, 0.0, 1.0) * 0.55;
    } else {
        let cam_up = vec3<f32>(u_frame.view[0][1], u_frame.view[1][1], u_frame.view[2][1]);
        let sz = p.pos.w * u_frame.sky_zenith.w * indoor_cull;
        wp = p.pos.xyz + (cam_right * c.x + cam_up * c.y) * sz;
        alpha = indoor_cull * u_frame.sky_zenith.w;
    }

    var out: VsOut;
    out.clip_pos = u_frame.view_proj * vec4<f32>(wp, 1.0);
    out.uv = c * 0.5 + 0.5;
    out.alpha = alpha;
    out.mode = out_mode;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (in.mode > 2.5) {
        // Splash ring: thin expanding annulus plus a tiny impact droplet, both
        // fading with the phase already folded into in.alpha.
        let d = length(in.uv * 2.0 - vec2<f32>(1.0));
        let x = (d - 0.74) / 0.17;
        let ring = exp(-x * x) * (1.0 - smoothstep(0.88, 1.0, d));
        let drop = exp(-d * d * 90.0) * 0.45;
        let soft = (ring * 0.9 + drop) * in.alpha;
        if (soft < 0.01) {
            discard;
        }
        return vec4<f32>(vec3<f32>(0.78, 0.86, 0.97) * 1.5, soft);
    }
    if (in.mode > 1.5) {
        // Soft line profile across the streak; the ends taper by construction.
        let across = 1.0 - abs(in.uv.x * 2.0 - 1.0);
        let soft = pow(clamp(across, 0.0, 1.0), 1.7) * in.alpha;
        if (soft < 0.01) {
            discard;
        }
        return vec4<f32>(vec3<f32>(0.72, 0.82, 0.95) * 2.0, soft);
    }
    let d = length(in.uv - vec2<f32>(0.5));
    let soft = smoothstep(0.5, 0.1, d) * in.alpha * 0.75;
    if (soft < 0.01) {
        discard;
    }
    return vec4<f32>(vec3<f32>(0.92, 0.96, 1.0) * 1.2, soft);
}
