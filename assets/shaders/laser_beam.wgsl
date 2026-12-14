@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;

// Additive tactical laser sight: a camera-facing billboard beam from laser_a.xyz to
// laser_b.xyz plus a glowing impact dot. laser_a.w is the beam intensity (0 = off),
// laser_b.w selects the IR variant (rendered red, only shown while NVG is active).

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local: vec2<f32>,
};

fn quad_corner(vid: u32) -> vec2<f32> {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    return corners[vid];
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let c = quad_corner(vid);
    let a = u_frame.laser_a.xyz;
    let b = u_frame.laser_b.xyz;
    let seg = b - a;
    let len = max(length(seg), 0.001);
    let dir = seg / len;
    var side = cross(dir, normalize(u_frame.cam_pos.xyz - a));
    if (length(side) < 1e-4) {
        side = cross(dir, vec3<f32>(0.0, 1.0, 0.0));
    }
    side = normalize(side);
    let width = 0.013;
    let wp = a + dir * (len * c.y) + side * (width * c.x);

    var out: VsOut;
    out.clip_pos = u_frame.view_proj * vec4<f32>(wp, 1.0);
    out.local = c;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let ir = clamp(u_frame.laser_b.w, 0.0, 1.0);
    let intensity = u_frame.laser_a.w;
    let core = exp(-in.local.x * in.local.x * 3.2);
    let ends = smoothstep(0.0, 0.015, in.local.y) * smoothstep(1.0, 0.985, in.local.y);
    let base = mix(vec3<f32>(0.10, 1.0, 0.30), vec3<f32>(1.0, 0.10, 0.06), ir);
    let gain = mix(7.0, 13.0, ir) * intensity;
    return vec4<f32>(base * core * ends * gain, 0.0);
}

@vertex
fn vs_impact(@builtin(vertex_index) vid: u32) -> VsOut {
    let c = quad_corner(vid);
    let p = u_frame.laser_b.xyz;
    let right = vec3<f32>(u_frame.view[0][0], u_frame.view[1][0], u_frame.view[2][0]);
    let up = vec3<f32>(u_frame.view[0][1], u_frame.view[1][1], u_frame.view[2][1]);
    let r = 0.055;
    let wp = p + (right * c.x + up * c.y) * r;

    var out: VsOut;
    out.clip_pos = u_frame.view_proj * vec4<f32>(wp, 1.0);
    out.local = c;
    return out;
}

@fragment
fn fs_impact(in: VsOut) -> @location(0) vec4<f32> {
    let ir = clamp(u_frame.laser_b.w, 0.0, 1.0);
    let intensity = u_frame.laser_a.w;
    let d = length(in.local);
    let glow = exp(-d * d * 7.0) + exp(-d * d * 1.6) * 0.35;
    let base = mix(vec3<f32>(0.10, 1.0, 0.30), vec3<f32>(1.0, 0.10, 0.06), ir);
    return vec4<f32>(base * glow * mix(4.0, 8.0, ir) * intensity, 0.0);
}
