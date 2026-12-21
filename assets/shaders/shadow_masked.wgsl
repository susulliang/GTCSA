// CSM depth-only pass for masked cutout geometry (v0.2.12 leaf cards).
//
// The opaque shadow pipeline is vertex-only, so a leaf card would cast the
// shadow of its full quad. This variant samples the same albedo texture with
// the same sampler, UV set and 0.45 cutoff the colour pass uses (see
// `pbr.wgsl`), so the dappled crown shadow matches the visible leaves instead
// of drawing card borders on the pavement.
//
// The material bind group is bound at group 1 by the renderer, and the linear
// sampler comes from the cascade group so no second material layout exists.

struct InstanceData {
    model: mat4x4<f32>,
    tint_snow: vec4<f32>,
};

struct CascadeUniform {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u_cascade: CascadeUniform;
@group(0) @binding(1) var<storage, read> u_instances: array<InstanceData>;
@group(0) @binding(2) var s_linear: sampler;

@group(1) @binding(0) var t_albedo: texture_2d<f32>;
@group(1) @binding(1) var t_normal: texture_2d<f32>;
@group(1) @binding(2) var t_arm: texture_2d<f32>;
@group(1) @binding(3) var t_surface_mask: texture_2d<f32>;

/// Must match the colour pass cutoff in `pbr.wgsl`.
const ALPHA_CUTOFF: f32 = 0.45;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
    @builtin(instance_index) instance_index: u32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let model = u_instances[in.instance_index].model;
    var out: VsOut;
    out.clip_pos = u_cascade.light_view_proj * model * vec4<f32>(in.pos, 1.0);
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) {
    // Same texture, sampler, UV and mip selection as the colour pass, so the
    // cutout is identical in both passes and the mip chain's preserved coverage
    // carries the dappled shadow instead of one solid card.
    let albedo = textureSample(t_albedo, s_linear, in.uv);
    if (albedo.a < ALPHA_CUTOFF) {
        discard;
    }
}
