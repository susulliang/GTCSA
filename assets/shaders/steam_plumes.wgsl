@group(0) @binding(0) var<uniform> u_frame: FrameUniforms;
@group(0) @binding(1) var<storage, read> b_vents: array<vec4<f32>>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let c = corners[vid];
    let vent_idx = iid / 12u;
    let puff_idx = iid % 12u;
    let vent = b_vents[vent_idx];

    let seed = f32(vent_idx) * 2.17 + f32(puff_idx) * 0.53;
    let phase = fract(u_frame.cam_pos.w * 0.22 + f32(puff_idx) / 12.0 + f32(vent_idx) * 0.19);
    let rise = phase * 2.75;
    let drift_x = sin(u_frame.cam_pos.w * 1.1 + seed) * (0.10 + phase * 0.28);
    let drift_z = cos(u_frame.cam_pos.w * 0.9 + seed * 1.3) * (0.10 + phase * 0.28);
    let center = vent.xyz + vec3<f32>(drift_x, 0.12 + rise, drift_z);

    let cam_right = vec3<f32>(u_frame.view[0][0], u_frame.view[1][0], u_frame.view[2][0]);
    let cam_up = vec3<f32>(u_frame.view[0][1], u_frame.view[1][1], u_frame.view[2][1]);
    let radius = max(vent.w, 0.55) * (0.75 + phase * 1.35);
    let wp = center + (cam_right * c.x + cam_up * c.y) * radius;

    var out: VsOut;
    out.clip_pos = u_frame.view_proj * vec4<f32>(wp, 1.0);
    out.uv = c * 0.5 + 0.5;
    // Fade smoothly in at vent grate and out as plume disperses upward
    out.alpha = sin(phase * 3.14159265) * 0.14;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let d = length(in.uv - vec2<f32>(0.5));
    let soft = smoothstep(0.5, 0.08, d);
    let a = soft * soft * in.alpha;
    if (a < 0.004) {
        discard;
    }
    let tint = mix(vec3<f32>(0.42, 0.56, 0.68), vec3<f32>(0.72, 0.78, 0.86), soft);
    return vec4<f32>(tint, a);
}
