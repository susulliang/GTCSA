struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u_shadow: ShadowUniform;

struct VsIn {
    @location(0) pos: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn) -> @builtin(position) vec4<f32> {
    return u_shadow.light_view_proj * u_shadow.model * vec4<f32>(in.pos, 1.0);
}
