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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let world_far = u_frame.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(world_far.xyz / world_far.w - u_frame.cam_pos.xyz);
    let sun = normalize(u_frame.sun_dir.xyz);
    let up = clamp(dir.y, 0.0, 1.0);

    var sky = mix(u_frame.sky_horizon.rgb, u_frame.sky_zenith.rgb, pow(up, 0.55));
    let sun_cos = max(dot(dir, sun), 0.0);
    let mie = pow(sun_cos, 18.0) * 0.45 + pow(sun_cos, 600.0) * 8.0;
    sky += u_frame.sun_color.rgb * mie * max(u_frame.sun_dir.w * 0.25, 0.05);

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
