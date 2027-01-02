// v0.3.1 shader chunk: clearcoat lobe (prefix `cc_`).
// Owner: WS-P1D. Prepended after common.wgsl and before the PBR body, so it
// may only use WGSL builtins and types from common.wgsl.
//
// ---------------------------------------------------------------------------
// Material opt-in encoding (`tint_snow.w`)
// ---------------------------------------------------------------------------
// `pbr.wgsl` packs per-instance `tint_snow = (tint.rgb, flags.w)`. The
// following `w` ranges are already claimed:
//   * w in [-0.5, 1.5)  : ordinary snow-accumulation weight (0.0 for most
//                         opaque materials).
//   * w in (-1.5, -0.5) : interior parallax-room flag (e.g. -1.0).
//   * w < -1.5          : bullet-time target flag (e.g. -2.0).
//   * w >= 1.5          : cream facade look flag (w == 2.0).
//
// The open-closed interval **w in [-0.5, 0.0)** is unused by all of the above
// and is reserved for clearcoat:
//
//     tint_snow.w = -0.5 * clearcoat_weight,   clearcoat_weight in (0, 1]
//
//   * w == 0.0            -> cc_weight == 0.0  (uncoated; default behaviour)
//   * w == -0.25          -> cc_weight == 0.5  (half-strength coat)
//   * w == -0.5           -> cc_weight == 1.0  (full car-paint clearcoat)
//
// Materials opt in by setting `snow_weight = -0.5 * weight` on their `DrawCmd`
// (or `ModelUniform`). Because `pbr.wgsl` tests interior with `w < -0.5`
// (strict) and snow with `max(w, 0.0)`, this range disables snow accumulation,
// is not treated as an interior room, is not a bullet-time target and is not
// a cream facade, so uncoated materials and all existing look flags are
// bit-identical to before. Note `w == -0.5` is the full-coat endpoint and is
// deliberately outside the strict interior interval.
// ---------------------------------------------------------------------------

const CC_PI: f32 = 3.14159265359;
/// IOR 1.5 (polyurethane / lacquer over base paint) normal-incidence F0.
const CC_F0_SCALAR: f32 = 0.04;
/// Recommended default coat roughness (authored range ~0.06–0.12).
const CC_DEFAULT_ROUGHNESS: f32 = 0.08;
const CC_MIN_ROUGHNESS: f32 = 0.03;
const CC_MAX_ROUGHNESS: f32 = 0.30;
/// Fraction of the base-layer specular energy transmitted through a full coat
/// (1 - F0 for IOR 1.5). Used by `cc_apply_energy`.
const CC_BASE_TRANSMITTANCE: f32 = 0.96;

/// Decodes the clearcoat weight from the per-instance tint/flags.
///
/// Returns 0.0 for every ordinary material and for every existing special
/// flag (interior, bullet-time target, cream facade, snow weight). Returns
/// `clamp(-2.0 * tint.w, 0.0, 1.0)` only for the reserved clearcoat range
/// `tint.w in [-0.5, 0.0)`, i.e. `tint.w = -0.5 * weight`.
fn cc_weight(tint: vec4<f32>) -> f32 {
    let w = tint.w;
    if (w < 0.0 && w >= -0.5) {
        return clamp(-2.0 * w, 0.0, 1.0);
    }
    return 0.0;
}

/// Schlick Fresnel for the coat interface.
fn cc_fresnel(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let m = clamp(1.0 - cos_theta, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (vec3<f32>(1.0) - f0) * (m2 * m2 * m);
}

/// GGX clearcoat specular lobe.
///
/// `n` surface normal, `v` view direction (towards the eye), `l` light
/// direction (towards the light), `rough` coat roughness (clamped to
/// [CC_MIN_ROUGHNESS, CC_MAX_ROUGHNESS], default CC_DEFAULT_ROUGHNESS = 0.08),
/// `f0` coat Fresnel reflectance at normal incidence (use vec3(0.04) for
/// IOR 1.5), `weight` clearcoat weight from `cc_weight` in [0, 1].
///
/// Returns the BRDF value multiplied by `n_dot_l` and `weight`, so the caller
/// adds it directly to the linear radiance accumulator:
///   `lo += cc_specular(n, v, l, rough, vec3(0.04), cc_w) * light_radiance;`
/// Returns vec3(0.0) for uncoated pixels (`weight <= 0`) or back-facing light.
fn cc_specular(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    rough: f32,
    f0: vec3<f32>,
    weight: f32,
) -> vec3<f32> {
    let w = clamp(weight, 0.0, 1.0);
    if (w <= 0.0) {
        return vec3<f32>(0.0);
    }
    let nn = normalize(n);
    let vv = normalize(v);
    let ll = normalize(l);
    let n_dot_l = dot(nn, ll);
    if (n_dot_l <= 0.0) {
        return vec3<f32>(0.0);
    }
    let n_dot_v = max(dot(nn, vv), 1e-4);
    let hv = vv + ll;
    let h = hv * inverseSqrt(max(dot(hv, hv), 1e-8));
    let n_dot_h = max(dot(nn, h), 0.0);
    let v_dot_h = max(dot(vv, h), 0.0);

    let a = clamp(rough, CC_MIN_ROUGHNESS, CC_MAX_ROUGHNESS);
    let alpha = a * a;
    let alpha2 = alpha * alpha;
    // Trowbridge-Reitz (GGX) normal distribution.
    let d = n_dot_h * n_dot_h * (alpha2 - 1.0) + 1.0;
    let ndf = alpha2 / (CC_PI * d * d + 1e-7);
    // Schlick-GGX geometry term (direct lighting k = (a + 1)^2 / 8).
    let k = (a + 1.0) * (a + 1.0) * 0.125;
    let g_v = n_dot_v / (n_dot_v * (1.0 - k) + k + 1e-6);
    let g_l = n_dot_l / (n_dot_l * (1.0 - k) + k + 1e-6);
    let g = g_v * g_l;
    let f = cc_fresnel(v_dot_h, f0);
    let spec = f * (ndf * g) / (4.0 * n_dot_v * n_dot_l + 1e-4);
    return spec * n_dot_l * w;
}

/// Energy-conserving blend of the base surface specular and the clearcoat
/// lobe. At full weight the base lobe is attenuated by the coat's average
/// Fresnel transmittance (1 - F0 for IOR 1.5) and the coat lobe is added on
/// top; `weight` blends the whole coat layer in from the uncoated base.
fn cc_apply_energy(base_spec: vec3<f32>, coat: vec3<f32>, weight: f32) -> vec3<f32> {
    let w = clamp(weight, 0.0, 1.0);
    let coated = base_spec * CC_BASE_TRANSMITTANCE + coat;
    return mix(base_spec, coated, w);
}

/// Parallax-corrected box-projected reflection direction for a local probe
/// axis-aligned box `[box_min, box_max]` captured at `probe_center`.
///
/// Mirrors `engine_render::gi::box_project_dir`: clamps `world_pos` into the
/// probe bounds, marches along normalized `refl_dir` to the exit face, and
/// returns the unit direction from `probe_center` to that hit point. Degenerate
/// directions fall back to `+Y`; degenerate boxes return normalized `refl_dir`.
/// Callers guard this behind `cc_w > 0.0` so uncoated pixels remain strictly
/// neutral.
fn cc_box_project_env(
    world_pos: vec3<f32>,
    refl_dir: vec3<f32>,
    probe_center: vec3<f32>,
    box_min: vec3<f32>,
    box_max: vec3<f32>,
) -> vec3<f32> {
    let dir_len2 = dot(refl_dir, refl_dir);
    if (dir_len2 <= 1e-10) {
        return vec3<f32>(0.0, 1.0, 0.0);
    }
    let d = refl_dir * inverseSqrt(dir_len2);
    let lo = min(box_min, box_max);
    let hi = max(box_min, box_max);
    let span = hi - lo;
    if (min(span.x, min(span.y, span.z)) <= 1e-4) {
        return d;
    }
    let origin = clamp(world_pos, lo, hi);
    let inv_d = vec3<f32>(
        select(1e12, 1.0 / d.x, abs(d.x) > 1e-6),
        select(1e12, 1.0 / d.y, abs(d.y) > 1e-6),
        select(1e12, 1.0 / d.z, abs(d.z) > 1e-6),
    );
    let t_max_axis = (hi - origin) * inv_d;
    let t_min_axis = (lo - origin) * inv_d;
    let t_exit = vec3<f32>(
        select(select(1e12, t_min_axis.x, d.x < -1e-6), t_max_axis.x, d.x > 1e-6),
        select(select(1e12, t_min_axis.y, d.y < -1e-6), t_max_axis.y, d.y > 1e-6),
        select(select(1e12, t_min_axis.z, d.z < -1e-6), t_max_axis.z, d.z > 1e-6),
    );
    let t_hit = max(min(t_exit.x, min(t_exit.y, t_exit.z)), 0.0);
    if (t_hit >= 1e11) {
        return d;
    }
    let hit = clamp(origin + d * t_hit, lo, hi);
    let v = hit - probe_center;
    let v_len2 = dot(v, v);
    if (v_len2 <= 1e-10) {
        return d;
    }
    return v * inverseSqrt(v_len2);
}
