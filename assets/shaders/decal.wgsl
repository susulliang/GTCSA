// Projected decal pass (v0.3.1 WS-P1C).
//
// Full-screen deferred-projection decal pass:
//   * reconstructs the world-space position of every scene pixel from the
//     scene depth buffer (inv_proj -> view position -> inv_view -> world),
//   * tests every decal up to a bounded per-pixel budget against its oriented
//     box (position, normal, tangent, size, rotation, projection depth along
//     the decal normal) with a bounding-sphere early reject,
//   * maps the local hit into the decal's atlas cell (`atlas_rect`), samples
//     the albedo (RGBA, alpha = coverage mask) and normal atlas, fades by edge
//     distance, depth tolerance and camera distance,
//   * accumulates up to MAX_DECALS_PER_PIXEL overlapping decals front-to-back
//     and returns premultiplied colour + alpha for alpha blending into HDR.
//
// Bindings:
//   0  uniform  DecalUniforms (camera inverses + count/max distance/gain/depth tolerance)
//   1  storage  array<DecalGpu> (72-byte DecalInstance records, read-only)
//   2  texture  atlas albedo (RGBA8UnormSrgb, alpha = mask)
//   3  texture  atlas normal (RGB8Unorm, tangent space, OpenGL +Y up)
//   4  depth    scene depth (Depth32Float), sampled by textureLoad
//   5  sampler  linear, clamp-to-edge

const MAX_DECALS_PER_PIXEL: u32 = 24u;

struct DecalUniforms {
    inv_view: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,   // xyz = camera world position, w = near plane
    params: vec4<f32>,    // x = instance count, y = max distance (m), z = HDR gain, w = depth tolerance (m)
};

// Tightly packed 72-byte record: matches `engine_render::DecalInstance`
// (`#[repr(C)]`, 18 x f32). WGSL vec3 members would pad to 16 bytes, so the
// fields are declared as scalars to keep the 4-byte stride.
struct DecalGpu {
    pos_x: f32, pos_y: f32, pos_z: f32,
    normal_x: f32, normal_y: f32, normal_z: f32,
    tangent_x: f32, tangent_y: f32, tangent_z: f32,
    size_x: f32, size_y: f32,
    rect_u0: f32, rect_v0: f32, rect_du: f32, rect_dv: f32,
    rotation: f32, opacity: f32, roughness: f32,
};

@group(0) @binding(0) var<uniform> u_decal: DecalUniforms;
@group(0) @binding(1) var<storage, read> decals: array<DecalGpu>;
@group(0) @binding(2) var t_albedo: texture_2d<f32>;
@group(0) @binding(3) var t_normal: texture_2d<f32>;
@group(0) @binding(4) var t_depth: texture_depth_2d;
@group(0) @binding(5) var s_linear: sampler;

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

fn load_depth(uv: vec2<f32>) -> f32 {
    let dims = vec2<f32>(textureDimensions(t_depth));
    let px = clamp(vec2<i32>(uv * dims), vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
    return textureLoad(t_depth, px, 0);
}

// Depth buffer is DirectX-style [0, 1] (near = 0, far = 1); uv has v = 0 at
// the top of the frame. Returns the world-space position of the pixel.
fn world_pos_from_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let clip = u_decal.inv_proj * vec4<f32>(ndc, depth, 1.0);
    let view_pos = clip.xyz / max(clip.w, 0.000001);
    let world = u_decal.inv_view * vec4<f32>(view_pos, 1.0);
    return world.xyz / max(world.w, 0.000001);
}

// Soft fade over the outer band of the decal footprint (metres).
fn edge_fade(px: f32, py: f32, half: vec2<f32>) -> f32 {
    let d = min(half.x - abs(px), half.y - abs(py));
    let w = max(min(half.x, half.y) * 0.12, 0.015);
    return smoothstep(0.0, w, d);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return vec4<f32>(0.0);
    }
    let depth = load_depth(uv);
    if (depth >= 0.9999) {
        return vec4<f32>(0.0); // sky
    }
    let world = world_pos_from_depth(uv, depth);
    let cam_pos = u_decal.cam_pos.xyz;
    let max_dist = max(u_decal.params.y, 0.1);
    let depth_tol = max(u_decal.params.w, 0.01);
    let gain = u_decal.params.z;
    let count = min(u32(u_decal.params.x), MAX_DECALS_PER_PIXEL);

    var acc_rgb = vec3<f32>(0.0);
    var acc_a = 0.0;

    for (var i = 0u; i < count; i = i + 1u) {
        if (acc_a >= 0.995) {
            break;
        }
        let d = decals[i];
        let center = vec3<f32>(d.pos_x, d.pos_y, d.pos_z);
        let size = vec2<f32>(max(d.size_x, 0.001), max(d.size_y, 0.001));
        let half = size * 0.5;
        let radius = length(half);

        // Cheap bounding-sphere reject before any frame construction.
        let rel = world - center;
        if (dot(rel, rel) > radius * radius) {
            continue;
        }
        let cam_dist = length(world - cam_pos);
        if (cam_dist > max_dist) {
            continue;
        }

        // Orthonormal decal frame: n = normal, t = tangent (re-orthogonalised),
        // b = cross(n, t), both rotated about n by `rotation`.
        var n = vec3<f32>(d.normal_x, d.normal_y, d.normal_z);
        let n_len = length(n);
        if (n_len < 0.00001) {
            continue;
        }
        n = n / n_len;
        var t = vec3<f32>(d.tangent_x, d.tangent_y, d.tangent_z);
        t = t - n * dot(t, n);
        if (length(t) < 0.00001) {
            t = cross(n, vec3<f32>(0.0, 1.0, 0.0));
            if (length(t) < 0.0001) {
                t = cross(n, vec3<f32>(1.0, 0.0, 0.0));
            }
        }
        t = normalize(t);
        let b = cross(n, t);
        let cr = cos(d.rotation);
        let sr = sin(d.rotation);
        let tx = t * cr + b * sr;
        let bx = b * cr - t * sr;

        let px = dot(rel, tx);
        let py = dot(rel, bx);
        let pz = dot(rel, n);
        if (abs(px) > half.x || abs(py) > half.y) {
            continue;
        }
        if (abs(pz) > depth_tol) {
            continue;
        }

        let f = edge_fade(px, py, half);
        if (f <= 0.001) {
            continue;
        }
        let dfade = 1.0 - smoothstep(depth_tol * 0.7, depth_tol, abs(pz));
        let cdist = 1.0 - smoothstep(max_dist * 0.72, max_dist, cam_dist);

        // Cell UV: u along +tangent, v with 0 at the top of the cell.
        let u_local = px / size.x + 0.5;
        let v_local = 0.5 - py / size.y;
        let atlas_uv = vec2<f32>(
            d.rect_u0 + u_local * d.rect_du,
            d.rect_v0 + v_local * d.rect_dv,
        );
        let albedo = textureSampleLevel(t_albedo, s_linear, atlas_uv, 0.0);
        let nts = textureSampleLevel(t_normal, s_linear, atlas_uv, 0.0).xyz * 2.0 - 1.0;

        let alpha = clamp(albedo.a * d.opacity * f * dfade * cdist, 0.0, 1.0);
        if (alpha <= 0.002) {
            continue;
        }

        let gloss = clamp(1.0 - d.roughness, 0.0, 1.0);
        let relief = 0.80 + 0.20 * clamp(nts.z, 0.0, 1.0);
        var col = albedo.rgb * relief * gain;
        // Glossy decals (oil, fresh paint) darken slightly and pick up a cool
        // sky sheen; rough stains keep their flat matte value.
        col = col * (1.0 - 0.22 * gloss) + vec3<f32>(0.05, 0.06, 0.08) * gloss;

        // Front-to-back premultiplied accumulation.
        let contrib = alpha * (1.0 - acc_a);
        acc_rgb = acc_rgb + col * contrib;
        acc_a = acc_a + contrib;
    }

    if (acc_a <= 0.002) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(acc_rgb, acc_a);
}
