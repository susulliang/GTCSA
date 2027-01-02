// Half-resolution screen-space reflections (v0.3.1 WS-P1A).
//
// View-space ray march driven by scene depth only:
//   * reconstructs view-space position from depth (`inv_proj`),
//   * derives a view-space normal from depth derivatives (closest-neighbour,
//     silhouette confidence),
//   * marches the reflection vector against the depth buffer with jittered
//     steps, thickness test, 5-step binary refinement, back-face rejection,
//   * weights the hit radiance by Schlick Fresnel, uniform roughness fade,
//     source/hit screen-edge fade and ray-distance fade.
//
// Output: RGB = reflection radiance premultiplied by the coverage mask,
//         A   = coverage mask in 0..1 (1 - A is the SSR-miss weight the planar
//               fallback pass uses).
// Sky pixels (depth >= 0.9999) are skipped.

@group(0) @binding(0) var<uniform> u_ssr: SsrUniforms;
@group(0) @binding(1) var t_hdr: texture_2d<f32>;
@group(0) @binding(2) var t_depth: texture_depth_2d;
@group(0) @binding(3) var s_linear: sampler;

struct SsrUniforms {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    inv_view: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,      // xyz = camera position, w = near plane
    params: vec4<f32>,       // x = intensity, y = max_dist, z = roughness, w = thickness
    params2: vec4<f32>,      // x = steps, y = edge fade, z = frame index, w = far plane
    target_size: vec4<f32>,  // xy = reflection target size (px), zw = scene size (px)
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
    let p = u_ssr.inv_proj * vec4<f32>(ndc, depth, 1.0);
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

    // Closest neighbour on each axis keeps silhouettes from smearing the normal.
    let dx_p = select(pr - center, center - pl, abs(dl - depth) < abs(dr - depth));
    let dy_p = select(pd - center, center - pu, abs(du - depth) < abs(dd - depth));
    let cr = cross(dx_p, dy_p);
    let cr_len = length(cr);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if (cr_len > 0.0000001) {
        n = cr / cr_len;
        // Face the camera (view space, camera at origin).
        if (dot(n, center) > 0.0) {
            n = -n;
        }
    }

    // Confidence drops on depth discontinuities (object silhouettes).
    let zc = max(-center.z, 0.05);
    let zl = -pl.z;
    let zr = -pr.z;
    let zu = -pu.z;
    let zd = -pd.z;
    let jump = max(max(abs(zl - zc), abs(zr - zc)), max(abs(zu - zc), abs(zd - zc)));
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
    let n = surf.n;
    let view_dir = normalize(-center);
    if (dot(n, view_dir) <= 0.01) {
        return vec4<f32>(0.0);
    }

    let roughness = clamp(u_ssr.params.z, 0.0, 1.0);
    let rough_fade = 1.0 - smoothstep(0.28, 0.60, roughness);
    if (rough_fade <= 0.001) {
        return vec4<f32>(0.0);
    }

    let intensity = clamp(u_ssr.params.x, 0.0, 4.0);
    let max_dist = max(u_ssr.params.y, 0.5);
    let thickness = max(u_ssr.params.w, 0.05);
    let steps = u32(clamp(u_ssr.params2.x, 1.0, 64.0));
    let fade = clamp(u_ssr.params2.y, 0.0, 0.5);
    let frame = u_ssr.params2.z;

    // Jittered reflection ray, biased off the surface to avoid self-hits.
    let rvec = reflect(normalize(center), n);
    let jitter = hash12(floor(in.clip_pos.xy) + vec2<f32>(frame * 5.588238, frame * 3.173));
    let bias = max(0.015, length(center) * 0.0025);
    let origin = center + n * bias;

    var prev_t = 0.0;
    var hit_t = 0.0;
    var hit_uv = vec2<f32>(0.0);
    var hit_valid = false;

    // Quadratic step distribution: fine near the origin, coarse far away.
    for (var i = 0u; i < steps; i++) {
        let f = (f32(i) + 0.35 + jitter * 0.65) / f32(steps);
        let t = max_dist * f * f;
        let p = origin + rvec * t;
        let clip = u_ssr.proj * vec4<f32>(p, 1.0);
        if (clip.w <= 0.001) {
            break;
        }
        let ndc = clip.xyz / clip.w;
        let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if (suv.x < 0.0 || suv.x > 1.0 || suv.y < 0.0 || suv.y > 1.0) {
            break;
        }
        let sd = load_depth(suv);
        if (sd >= 0.9999) {
            prev_t = t;
            continue;
        }
        let sp = view_pos_from_depth(suv, sd);
        let diff = -p.z - (-sp.z);
        let tol = thickness + (t - prev_t) * 0.35;
        if (diff > 0.0 && diff < tol) {
            hit_t = t;
            hit_uv = suv;
            hit_valid = true;
            break;
        }
        prev_t = t;
    }

    if (!hit_valid) {
        return vec4<f32>(0.0);
    }

    // Binary refinement between the last in-front sample and the first behind.
    var lo = prev_t;
    var hi = hit_t;
    for (var k = 0u; k < 5u; k++) {
        let mid = (lo + hi) * 0.5;
        let p = origin + rvec * mid;
        let clip = u_ssr.proj * vec4<f32>(p, 1.0);
        if (clip.w <= 0.001) {
            break;
        }
        let ndc = clip.xyz / clip.w;
        let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if (suv.x < 0.0 || suv.x > 1.0 || suv.y < 0.0 || suv.y > 1.0) {
            break;
        }
        let sd = load_depth(suv);
        if (sd >= 0.9999) {
            hi = mid;
            continue;
        }
        let sp = view_pos_from_depth(suv, sd);
        if (-p.z > -sp.z) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hit_t = (lo + hi) * 0.5;

    let hp = origin + rvec * hit_t;
    let hclip = u_ssr.proj * vec4<f32>(hp, 1.0);
    if (hclip.w <= 0.001) {
        return vec4<f32>(0.0);
    }
    let hndc = hclip.xyz / hclip.w;
    hit_uv = vec2<f32>(hndc.x * 0.5 + 0.5, 0.5 - hndc.y * 0.5);
    if (hit_uv.x < 0.0 || hit_uv.x > 1.0 || hit_uv.y < 0.0 || hit_uv.y > 1.0) {
        return vec4<f32>(0.0);
    }

    // Back-face rejection: the ray must arrive from the front of the hit surface.
    let hd = load_depth(hit_uv);
    if (hd >= 0.9999) {
        return vec4<f32>(0.0);
    }
    let hcenter = view_pos_from_depth(hit_uv, hd);
    let hsurf = derive_normal(hit_uv, hcenter, hd);
    if (dot(hsurf.n, rvec) > 0.02) {
        return vec4<f32>(0.0);
    }

    // Screen-border fade on both the source and the reflected sample.
    let e = max(fade, 0.001);
    let src_edge = smoothstep(0.0, e, uv.x)
        * smoothstep(0.0, e, 1.0 - uv.x)
        * smoothstep(0.0, e, uv.y)
        * smoothstep(0.0, e, 1.0 - uv.y);
    let dst_edge = smoothstep(0.0, e, hit_uv.x)
        * smoothstep(0.0, e, 1.0 - hit_uv.x)
        * smoothstep(0.0, e, hit_uv.y)
        * smoothstep(0.0, e, 1.0 - hit_uv.y);
    let dist_fade = 1.0 - smoothstep(0.65 * max_dist, max_dist, hit_t);

    let cos_theta = saturate(dot(n, view_dir));
    let fresnel = 0.04 + 0.96 * pow(1.0 - cos_theta, 5.0);

    let hit_sample = clamp(hit_uv, vec2<f32>(0.001), vec2<f32>(0.999));
    let refl = textureSampleLevel(t_hdr, s_linear, hit_sample, 0.0).rgb;
    let refl_clamped = min(refl, vec3<f32>(32.0));

    let mask = clamp(
        fresnel * rough_fade * src_edge * dst_edge * dist_fade * surf.conf * hsurf.conf,
        0.0,
        1.0,
    );
    if (mask < 0.0005) {
        return vec4<f32>(0.0);
    }
    let rgb = refl_clamped * mask * intensity;
    return vec4<f32>(rgb, mask);
}
