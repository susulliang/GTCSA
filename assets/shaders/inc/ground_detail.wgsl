// v0.3.1 shader chunk: ground material stack (prefix `gd_`).
// Owner: WS-P0D. Prepended after common.wgsl and before the PBR body.
//
// Bindings owned by this chunk (group(1) bindings 4..7 of the material bind
// group, all neutral 1x1 stand-ins for non-ground materials):
//   4 = macro.png   R value drift (128 neutral), G hue drift (128 neutral),
//                   B wear/dirt accumulation (0 clean), A 255
//   5 = seams.png   R joint line mask (1 joint), G per-brick/stone hash,
//                   B bevel/height (same field as height.png), A 255
//   6 = height.png  L height (0 joint floor .. 255 stone crown)
//   7 = u_ground    x = is_ground flag (0/1), y = tile_metres (manifest)
//
// UV convention (tools/fixtures/v031_visual_contract.json): world-space
// top-down projection onto XZ, uv = world_xz / tile_metres. `tile_metres` is
// the manifest value for the set and is supplied through `u_ground.params.y`.
// Every sample below is taken at the *bombed* UV returned by `gd_tile`, so the
// base albedo/normal/ARM maps (which pbr.wgsl also samples at `gt.uv`) and the
// seam/height maps stay registered while each world-space tile cell is rotated,
// flipped and offset by a stable hash. The tangent frame handed to the normal
// map is rotated by the same per-cell transform so bevels still catch the sun
// from the right side.
//
// Cost: no loops, one hash per cell + one value noise for breakup, at most a
// handful of texture fetches per pixel; everything is skipped when the flag is
// off (`is_ground < 0.5`), so non-ground surfaces pay only a uniform compare.

struct GdParams {
    params: vec4<f32>, // x = is_ground (0/1), y = tile_metres, z/w spare
};

@group(1) @binding(4) var t_ground_macro: texture_2d<f32>;
@group(1) @binding(5) var t_ground_seams: texture_2d<f32>;
@group(1) @binding(6) var t_ground_height: texture_2d<f32>;
@group(1) @binding(7) var<uniform> u_ground: GdParams;

/// Stochastic per-cell tile transform for a world XZ position.
struct GdTile {
    /// Texture UV inside the bombed cell.
    uv: vec2<f32>,
    /// World XZ direction of the texture +U axis (unit, rotates with the cell).
    tangent_xz: vec2<f32>,
    /// World XZ direction of the texture +V axis (unit).
    bitangent_xz: vec2<f32>,
    /// Integer world cell coordinates (useful for debugging / per-cell hashes).
    cell: vec2<f32>,
    /// Stable per-cell hash in [0, 1).
    hash: f32,
};

/// Ground shading context assembled once per fragment by pbr.wgsl.
struct GdSurface {
    is_ground: f32,
    tile_metres: f32,
    view_z: f32,
    n: vec3<f32>,
    t: vec3<f32>,
    b: vec3<f32>,
    /// World-space derivatives of the *unbombed* projected UV (`world_xz /
    /// tile_metres`). Used for explicit mip selection via textureSampleGrad so
    /// the bombed UV's cell-boundary discontinuities never poison the mips.
    uv_dx: vec2<f32>,
    uv_dy: vec2<f32>,
};

fn gd_hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

/// Smooth 2D value noise (4 hash taps), private to this chunk so it validates
/// standalone with common.wgsl only.
fn gd_vnoise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = gd_hash21(i);
    let b = gd_hash21(i + vec2<f32>(1.0, 0.0));
    let c = gd_hash21(i + vec2<f32>(0.0, 1.0));
    let d = gd_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

/// Stochastic tile bombing: maps a world XZ position to a tile-local UV with a
/// per-cell 0/90/180/270 rotation, optional X flip and per-cell offset. The
/// tangent/bitangent axes are rotated by the same transform so normal maps stay
/// consistent with world lighting.
fn gd_tile(world_xz: vec2<f32>, tile_metres: f32) -> GdTile {
    let tile = max(tile_metres, 0.05);
    let w = world_xz / tile;
    let cell = floor(w);
    let local = fract(w);
    let h0 = gd_hash21(cell + vec2<f32>(0.37, 0.11));
    let h1 = gd_hash21(cell * 1.37 + vec2<f32>(11.3, 7.9));
    let rot = u32(floor(h0 * 4.0)) & 3u;

    var q = local;
    var tu = vec2<f32>(1.0, 0.0);
    var tv = vec2<f32>(0.0, 1.0);
    if (rot == 0u) {
        q = local;
        tu = vec2<f32>(1.0, 0.0);
        tv = vec2<f32>(0.0, 1.0);
    } else if (rot == 1u) {
        q = vec2<f32>(local.y, 1.0 - local.x);
        tu = vec2<f32>(0.0, 1.0);
        tv = vec2<f32>(-1.0, 0.0);
    } else if (rot == 2u) {
        q = vec2<f32>(1.0 - local.x, 1.0 - local.y);
        tu = vec2<f32>(-1.0, 0.0);
        tv = vec2<f32>(0.0, -1.0);
    } else {
        q = vec2<f32>(1.0 - local.y, local.x);
        tu = vec2<f32>(0.0, -1.0);
        tv = vec2<f32>(1.0, 0.0);
    }
    if (h1 > 0.5) {
        q.x = 1.0 - q.x;
        tu = -tu;
    }
    // Per-cell translation inside the tile; fract keeps it seamless because
    // every ground map is tileable.
    let offset = vec2<f32>(h1, gd_hash21(cell + vec2<f32>(5.3, 2.9)));
    q = fract(q + offset);

    return GdTile(q, tu, tv, cell, h0);
}

/// Projects a world-XZ direction onto the tangent plane of `n` and normalises.
fn gd_world_tangent(dir_xz: vec2<f32>, n: vec3<f32>) -> vec3<f32> {
    let raw = vec3<f32>(dir_xz.x, 0.0, dir_xz.y);
    let proj = raw - n * dot(raw, n);
    let len = length(proj);
    if (len < 1e-4) {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    return proj / len;
}

/// Ground height (0 joint floor .. 1 stone crown) at a world XZ position,
/// used by the POM march in pbr.wgsl. Level 0 only: the march needs exact
/// texel heights, not mip averages.
fn gd_tile_height(world_xz: vec2<f32>, tile_metres: f32, samp: sampler) -> f32 {
    let gt = gd_tile(world_xz, tile_metres);
    return clamp(textureSampleLevel(t_ground_height, samp, gt.uv, 0.0).r, 0.0, 1.0);
}

fn gd_macro_sample(world_pos: vec3<f32>, samp: sampler, surf: GdSurface) -> vec4<f32> {
    let scale = 8.0 * max(surf.tile_metres, 0.05);
    let m_uv = world_pos.xz / scale;
    return textureSampleGrad(
        t_ground_macro,
        samp,
        m_uv,
        surf.uv_dx * 0.125,
        surf.uv_dy * 0.125,
    );
}

fn gd_seam_sample(uv: vec2<f32>, samp: sampler, surf: GdSurface) -> vec4<f32> {
    return textureSampleGrad(t_ground_seams, samp, uv, surf.uv_dx, surf.uv_dy);
}

fn gd_height_sample(uv: vec2<f32>, samp: sampler, surf: GdSurface) -> f32 {
    return clamp(textureSampleGrad(t_ground_height, samp, uv, surf.uv_dx, surf.uv_dy).r, 0.0, 1.0);
}

/// Macro-scale albedo variation (8-32 m value/hue drift) in world space, plus
/// subtle procedural breakup and grime from `macro.png` B.
fn gd_macro_albedo(
    base: vec3<f32>,
    world_pos: vec3<f32>,
    uv: vec2<f32>,
    samp: sampler,
    surf: GdSurface,
) -> vec3<f32> {
    if (surf.is_ground < 0.5) {
        return base;
    }
    let tile = max(surf.tile_metres, 0.05);
    let m = gd_macro_sample(world_pos, samp, surf);
    let value = (m.r - 0.5) * 2.0; // -1..1 value drift
    let hue = (m.g - 0.5) * 2.0; // -1..1 warm/cool drift
    let wear = clamp(m.b, 0.0, 1.0);

    let n_lo = gd_vnoise2(world_pos.xz * (0.55 / tile) + vec2<f32>(3.7, 1.3));
    let n_hi = gd_vnoise2(world_pos.xz * (2.3 / tile) + vec2<f32>(9.1, 4.2));

    var c = base;
    c *= 1.0 + value * 0.11 + (n_lo - 0.5) * 0.07 + (n_hi - 0.5) * 0.035;
    let warm = vec3<f32>(1.055, 1.005, 0.935);
    let cool = vec3<f32>(0.945, 0.99, 1.065);
    c *= mix(cool, warm, clamp(hue * 0.5 + 0.5, 0.0, 1.0));
    let luma = dot(c, vec3<f32>(0.299, 0.587, 0.114));
    let grime = clamp(wear * 0.75 + (n_lo - 0.5) * 0.4, 0.0, 1.0) * 0.30;
    c = mix(c, vec3<f32>(luma) * vec3<f32>(0.72, 0.68, 0.60), grime);
    return max(c, vec3<f32>(0.0));
}

/// Macro roughness variation plus per-brick hash roughness and matte joints.
fn gd_macro_roughness(
    rough: f32,
    world_pos: vec3<f32>,
    uv: vec2<f32>,
    samp: sampler,
    surf: GdSurface,
) -> f32 {
    if (surf.is_ground < 0.5) {
        return rough;
    }
    let tile = max(surf.tile_metres, 0.05);
    let m = gd_macro_sample(world_pos, samp, surf);
    let s = gd_seam_sample(uv, samp, surf);
    let joint = clamp(s.r, 0.0, 1.0);
    let brick = clamp(s.g, 0.0, 1.0);
    let n = gd_vnoise2(world_pos.xz * (1.9 / tile) + vec2<f32>(5.0, 2.0));

    var r = rough;
    r += ((m.r - 0.5) * 2.0) * 0.045; // macro value drift
    r += clamp(m.b, 0.0, 1.0) * 0.10; // wear/dirt accumulates roughness
    r += (brick - 0.5) * 0.09; // per-stone roughness variation
    r += joint * 0.22; // mortar/joint faces are matte
    r += (n - 0.5) * 0.04; // fine breakup
    return clamp(r, 0.04, 0.99);
}

/// Joint darkening + per-brick/stone tone and hue from `seams.png`.
/// Returns a multiplier applied to albedo (1.0 = unchanged).
fn gd_seam_factor(
    uv: vec2<f32>,
    world_pos: vec3<f32>,
    samp: sampler,
    surf: GdSurface,
) -> vec3<f32> {
    if (surf.is_ground < 0.5) {
        return vec3<f32>(1.0);
    }
    let tile = max(surf.tile_metres, 0.05);
    let s = gd_seam_sample(uv, samp, surf);
    let joint = clamp(s.r, 0.0, 1.0);
    let brick = clamp(s.g, 0.0, 1.0);
    let bevel = clamp(s.b, 0.0, 1.0);
    let m = gd_macro_sample(world_pos, samp, surf);
    let grime = clamp(
        clamp(m.b, 0.0, 1.0) + (gd_vnoise2(world_pos.xz * (3.1 / tile)) - 0.5) * 0.5,
        0.0,
        1.0,
    );

    // Joints read as warm weathered grey instead of pure black outlines;
    // per-stone tone stays within +-10%.
    let joint_dark = 1.0 - joint * (0.28 + 0.08 * grime);
    let joint_tint = mix(vec3<f32>(1.0), vec3<f32>(1.04, 1.01, 0.95), joint);
    let tone = 0.90 + brick * 0.20;
    let warm_b = vec3<f32>(1.03, 1.0, 0.95);
    let cool_b = vec3<f32>(0.96, 1.0, 1.05);
    let hue_b = mix(cool_b, warm_b, brick);
    let bevel_lift = 1.0 + (bevel - 0.5) * 0.07;
    return hue_b * joint_tint * (tone * joint_dark * bevel_lift);
}

/// Aggregate detail normal perturbation: height-map bevel gradient (faded with
/// distance) plus two procedural micro-aggregate scales near the camera.
fn gd_aggregate_normal(
    n: vec3<f32>,
    world_pos: vec3<f32>,
    uv: vec2<f32>,
    samp: sampler,
    surf: GdSurface,
) -> vec3<f32> {
    if (surf.is_ground < 0.5) {
        return n;
    }
    let tile = max(surf.tile_metres, 0.05);
    let dims = vec2<f32>(textureDimensions(t_ground_height));
    let texel = 1.0 / max(dims, vec2<f32>(1.0));
    let h0 = gd_height_sample(uv, samp, surf);
    let hx = gd_height_sample(uv + vec2<f32>(texel.x, 0.0), samp, surf) - h0;
    let hy = gd_height_sample(uv + vec2<f32>(0.0, texel.y), samp, surf) - h0;

    let fade = 1.0 - smoothstep(18.0, 55.0, surf.view_z);
    let agg_fade = 1.0 - smoothstep(6.0, 26.0, surf.view_z);
    let g1 = gd_vnoise2(world_pos.xz * (36.0 / tile));
    let g2 = gd_vnoise2(world_pos.xz * (83.0 / tile) + vec2<f32>(4.7, 8.3));

    let strength = 1.56 * fade;
    var nx = -hx * strength;
    var ny = -hy * strength;
    nx += (g1 - 0.5) * 0.30 * agg_fade;
    ny += (g2 - 0.5) * 0.22 * agg_fade;

    let pert = surf.t * nx + surf.b * ny;
    return normalize(n + pert);
}
