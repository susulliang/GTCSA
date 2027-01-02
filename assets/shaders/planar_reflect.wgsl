// Planar reflection fallback for wet/polished ground (v0.3.1 WS-P1A).
//
// The integrator renders the mirrored scene into the planar target using the
// mirrored view-projection from `PlanarPass::mirror_camera`. This shader then
// projects that texture onto the horizontal mirror plane y = plane_y:
//   * reconstructs view/world position and normal from scene depth,
//   * keeps only up-facing pixels whose world Y sits within `height` of the
//     mirror plane (ground mask),
//   * samples the planar texture at the screen UV of the ground pixel with a
//     roughness-driven distortion offset (normal tilt + animated jitter),
//   * weights by Schlick Fresnel, roughness fade, screen-edge fade and a
//     gentle far-distance fade.
//
// Output: RGB = planar reflection radiance premultiplied by the coverage mask,
//         A   = ground coverage mask in 0..1.
// The integrator blends planar where SSR missed: `mask *= (1 - ssr.a)`.

@group(0) @binding(0) var<uniform> u_planar: PlanarUniforms;
@group(0) @binding(1) var t_hdr: texture_2d<f32>;
@group(0) @binding(2) var t_depth: texture_depth_2d;
@group(0) @binding(3) var t_planar: texture_2d<f32>;
@group(0) @binding(4) var s_linear: sampler;

struct PlanarUniforms {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    inv_view: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    cam_pos_plane: vec4<f32>, // xyz = camera position, w = plane_y
    params: vec4<f32>,        // x = height, y = roughness, z = intensity, w = distortion
    params2: vec4<f32>,       // x = res_scale, y = edge fade, z = frame index, w = far plane
    target_size: vec4<f32>,   // xy = output size (px), zw = planar target size (px)
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    out.clip_pos = vec4<f32>(pos[vid], 0.0, 1.0);
    out.uv = vec2<f32>(pos[vid].x * 0.5 + 0.5, 0.5 - pos[vid].y * 0.5);
    return out;
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn load_depth(uv: vec2<f32>) -> f32 {
    let dims = vec2<f32>(textureDimensions(t_depth));
    let px = clamp(vec2<i32>(uv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
    return textureLoad(t_depth, px, 0);
}

fn view_pos_from_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let p = u_planar.inv_proj * vec4<f32>(ndc, depth, 1.0);
    return p.xyz / max(p.w, 0.000001);
}

struct SurfaceNormal {
    n: vec3<f32>,
    conf: f32,
};

fn derive_normal(uv: vec2<f32>, center: vec3<f32>, depth: f32) -> SurfaceNormal {
    let dims = vec2<f32>(textureDimensions(t_depth));
    let texel = 1.0 / dims;
    let uv_l = uv - vec2<f32>(texel.x, 0.0);
    let uv_r = uv + vec2<f32>(texel.x, 0.0);
    let uv_u = uv - vec2<f32>(0.0, texel.y);
    let uv_d = uv + vec2<f32>(0.0, texel.y);
    let dl = load_depth(uv_l);
    let dr = load_depth(uv_r);
    let du = load_depth(uv_u);
    let dd = load_depth(uv_d);
    let pl = view_pos_from_depth(uv_l, dl);
    let pr = view_pos_from_depth(uv_r, dr);
    let pu = view_pos_from_depth(uv_u, du);
    let pd = view_pos_from_depth(uv_d, dd);

    let dx_p = select(pr - center, center - pl, abs(dl - depth) < abs(dr - depth));
    let dy_p = select(pd - center, center - pu, abs(du - depth) < abs(dd - depth));
    let cr = cross(dx_p, dy_p);
    let cr_len = length(cr);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if (cr_len > 0.0000001) {
        n = cr / cr_len;
        if (dot(n, center) > 0.0) {
            n = -n;
        }
    }

    let zc = max(-center.z, 0.05);
    let jump = max(
        max(abs(-pl.z - zc), abs(-pr.z - zc)),
        max(abs(-pu.z - zc), abs(-pd.z - zc)),
    );
    let rel = jump / max(zc, 0.1);
    let conf = 1.0 - smoothstep(0.08, 0.35, rel);
    return SurfaceNormal(n, conf);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return vec4<f32>(0.0);
    }
    let d0 = load_depth(uv);
    if (d0 >= 0.9999) {
        return vec4<f32>(0.0);
    }

    let center = view_pos_from_depth(uv, d0);
    let surf = derive_normal(uv, center, d0);
    let view_dir = normalize(-center);
    if (dot(surf.n, view_dir) <= 0.01) {
        return vec4<f32>(0.0);
    }

    // World-space position and normal.
    let world = (u_planar.inv_view * vec4<f32>(center, 1.0)).xyz;
    let rot = mat3x3<f32>(
        u_planar.inv_view[0].xyz,
        u_planar.inv_view[1].xyz,
        u_planar.inv_view[2].xyz,
    );
    let wn = normalize(rot * surf.n);

    let plane_y = u_planar.cam_pos_plane.w;
    // `height == 0` (default) falls back to a 0.35 m ground band.
    let height = max(u_planar.params.x, 0.35);
    let dy = world.y - plane_y;
    let up_facing = smoothstep(0.72, 0.94, wn.y);
    let band = smoothstep(-0.65, 0.0, dy) * (1.0 - smoothstep(0.15, max(height, 0.85), dy));
    let ground = up_facing * band;
    if (ground < 0.001) {
        return vec4<f32>(0.0);
    }

    let roughness = clamp(u_planar.params.y, 0.0, 1.0);
    let intensity = clamp(u_planar.params.z, 0.0, 4.0);
    if (intensity <= 0.0005) {
        return vec4<f32>(0.0);
    }
    let distort = max(u_planar.params.w, 0.0);
    let fade = clamp(u_planar.params2.y, 0.0, 0.5);
    let frame = u_planar.params2.z;

    // Roughness-driven distortion: normal tilt + animated jitter in screen UV.
    let jitter = vec2<f32>(
        hash12(floor(in.clip_pos.xy) + vec2<f32>(frame * 4.13, 1.7)),
        hash12(floor(in.clip_pos.xy) + vec2<f32>(7.3, frame * 2.71)),
    ) - vec2<f32>(0.5);
    let tilt = vec2<f32>(wn.x, wn.z);
    let offs = (jitter * 0.6 + tilt * 0.8) * distort * (0.35 + roughness * 2.5);
    let uv_p = uv + offs;
    let uv_c = clamp(uv_p, vec2<f32>(0.001), vec2<f32>(0.999));

    let planar_col = textureSampleLevel(t_planar, s_linear, uv_c, 0.0).rgb;

    // Rough surfaces lean on the current-frame HDR grab instead of the sharp
    // mirror; zero at the default wet-ground roughness.
    let rough_mix = smoothstep(0.35, 0.8, roughness) * 0.5;
    let hdr_col = textureSampleLevel(t_hdr, s_linear, uv_c, 0.0).rgb;
    let col = mix(planar_col, hdr_col, rough_mix);

    let rough_fade = 1.0 - smoothstep(0.30, 0.65, roughness);
    let cos_theta = saturate(dot(wn, normalize(u_planar.cam_pos_plane.xyz - world)));
    let fresnel = min(0.04 + 0.96 * pow(1.0 - cos_theta, 5.0), 0.72);

    let e = max(fade, 0.001);
    let src_edge = smoothstep(0.0, e, uv.x)
        * smoothstep(0.0, e, 1.0 - uv.x)
        * smoothstep(0.0, e, uv.y)
        * smoothstep(0.0, e, 1.0 - uv.y);
    let dst_edge = smoothstep(0.0, e, uv_p.x)
        * smoothstep(0.0, e, 1.0 - uv_p.x)
        * smoothstep(0.0, e, uv_p.y)
        * smoothstep(0.0, e, 1.0 - uv_p.y);
    let far = max(u_planar.params2.w, 1.0);
    let far_fade = 1.0 - smoothstep(0.75 * far, far, length(center));

    let mask = clamp(
        ground * rough_fade * fresnel * src_edge * dst_edge * far_fade * surf.conf,
        0.0,
        1.0,
    );
    if (mask < 0.0005) {
        return vec4<f32>(0.0);
    }
    let rgb = min(col, vec3<f32>(4.5)) * mask * intensity;
    return vec4<f32>(rgb, mask);
}
