struct HudVertex {
    @location(0) pos: vec2<f32>, // normalized screen [-1..1] or pixel space converted in VS
    @location(1) color: vec4<f32>,
};

struct HudUniform {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u_hud: HudUniform;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(in: HudVertex) -> VsOut {
    let ndc_x = (in.pos.x / u_hud.screen_size.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (in.pos.y / u_hud.screen_size.y) * 2.0;
    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return in.color;
}
