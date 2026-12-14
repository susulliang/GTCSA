struct SnowParticle {
    pos: vec4<f32>, // xyz = world pos, w = size
    vel: vec4<f32>, // xyz = velocity, w = seed
};

@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var<storage, read_write> b_particles: array<SnowParticle>;
@group(0) @binding(2) var t_roof_height: texture_2d<f32>;
@group(0) @binding(3) var s_linear: sampler;
@group(0) @binding(4) var<storage, read> b_particles_ro: array<SnowParticle>;

@compute @workgroup_size(64)
fn cs_update(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&b_particles)) {
        return;
    }
    var p = b_particles[idx];
    let dt = 0.016;
    let wind = vec3<f32>(1.8 * u_frame.sky_zenith.w, -3.2 - 1.5 * u_frame.sky_zenith.w, 0.8);
    let sway = vec3<f32>(sin(u_frame.cam_pos.w * 1.7 + p.vel.w), 0.0, cos(u_frame.cam_pos.w * 1.3 + p.vel.w)) * 0.6;
    p.pos = vec4<f32>(p.pos.xyz + (wind + sway) * dt, p.pos.w);

    // Respawn around camera box
    let rel = p.pos.xyz - u_frame.cam_pos.xyz;
    if (rel.y < -8.0 || abs(rel.x) > 26.0 || abs(rel.z) > 26.0) {
        p.pos.x = u_frame.cam_pos.x + (fract(sin(p.vel.w + u_frame.cam_pos.w) * 43758.5) - 0.5) * 48.0;
        p.pos.z = u_frame.cam_pos.z + (fract(cos(p.vel.w * 1.3 + u_frame.cam_pos.w) * 23421.7) - 0.5) * 48.0;
        p.pos.y = u_frame.cam_pos.y + 14.0 + fract(p.vel.w * 0.13) * 8.0;
    }
    b_particles[idx] = p;
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    let p = b_particles_ro[iid];
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let c = corners[vid];

    // Cull indoors using roof heightmap
    let map_uv = (p.pos.xz + vec2<f32>(64.0, 64.0)) / 128.0;
    let roof_y = textureSampleLevel(t_roof_height, s_linear, map_uv, 0.0).r;
    let indoor_cull = step(roof_y, p.pos.y - 0.2);

    let cam_right = vec3<f32>(u_frame.view[0][0], u_frame.view[1][0], u_frame.view[2][0]);
    let cam_up = vec3<f32>(u_frame.view[0][1], u_frame.view[1][1], u_frame.view[2][1]);
    let sz = p.pos.w * u_frame.sky_zenith.w * indoor_cull;
    let wp = p.pos.xyz + (cam_right * c.x + cam_up * c.y) * sz;

    var out: VsOut;
    out.clip_pos = u_frame.view_proj * vec4<f32>(wp, 1.0);
    out.uv = c * 0.5 + 0.5;
    out.alpha = indoor_cull * u_frame.sky_zenith.w;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let d = length(in.uv - vec2<f32>(0.5));
    let soft = smoothstep(0.5, 0.1, d) * in.alpha * 0.75;
    if (soft < 0.01) {
        discard;
    }
    return vec4<f32>(vec3<f32>(0.92, 0.96, 1.0) * 1.2, soft);
}
