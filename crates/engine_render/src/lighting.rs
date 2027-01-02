//! Workstream I: lighting, exposure and atmosphere inputs shared by the HDR PBR
//! and post shaders.
//!
//! Everything in this module is plain data so it can be validated without a GPU:
//! - [`AtmosphereSettings`] owns the three mist band edges and the maximum mix.
//! - [`StreetEnvCard`] is a baked local street/sky card projected to an L0+L1
//!   spherical harmonic. It replaces the analytic sky reflection for one region
//!   (three multiplies per pixel, no cubemap fetch, no per-frame recapture).
//! - [`DebugView`] selects the opt-in diagnostic views used to inspect the wet,
//!   emission and cover/roof paths.
//!
//! All three are uploaded in `FrameUniforms` and default to values that keep the
//! pre-workstream appearance: no card, the legacy mist curve and no debug view.

use crate::gi::LocalLightGpu;
use glam::Vec3;

/// Maximum distance (metres) from the camera for practical hero lights
/// (streetlamps, neon clusters, lanterns, headlights) to qualify for priority
/// local-light slots.
pub const HERO_LIGHT_MAX_DIST_M: f32 = 65.0;

/// Ranks nearest and highest-intensity local lights within
/// [`HERO_LIGHT_MAX_DIST_M`] (65 m) so practical streetlamps and neon clusters
/// always win local-light slots.
///
/// Lights with non-finite fields, non-positive radius or intensity, or distance
/// beyond [`HERO_LIGHT_MAX_DIST_M`] are filtered out. Scoring combines
/// intensity, luminance (with a floor so saturated crimson/cyan/magenta neon is
/// not starved), radius reach, and smooth inverse-square distance falloff.
pub fn prioritize_hero_lights(
    lights: &[LocalLightGpu],
    camera_pos: Vec3,
    max_slots: usize,
) -> Vec<LocalLightGpu> {
    if max_slots == 0 || lights.is_empty() || !camera_pos.is_finite() {
        return Vec::new();
    }

    let mut ranked: Vec<(usize, f32, f32, LocalLightGpu)> = lights
        .iter()
        .enumerate()
        .filter_map(|(idx, &light)| {
            let pos = Vec3::new(
                light.pos_radius[0],
                light.pos_radius[1],
                light.pos_radius[2],
            );
            let radius = light.pos_radius[3];
            let color = Vec3::new(light.color_int[0], light.color_int[1], light.color_int[2]);
            let intensity = light.color_int[3];

            if !pos.is_finite()
                || !color.is_finite()
                || !radius.is_finite()
                || !intensity.is_finite()
                || radius <= 0.0
                || intensity <= 0.0
            {
                return None;
            }

            let dist = pos.distance(camera_pos);
            if !dist.is_finite() || dist > HERO_LIGHT_MAX_DIST_M {
                return None;
            }

            let r = color.x.max(0.0);
            let g = color.y.max(0.0);
            let b = color.z.max(0.0);
            let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).max(0.25);
            let reach_boost = 1.0 + (radius / 25.0).clamp(0.0, 1.0) * 0.25;
            let score = (intensity * luma * reach_boost) / (1.0 + dist * dist * 0.04);

            Some((idx, dist, score, light))
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.2.total_cmp(&a.2)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    ranked.truncate(max_slots);
    ranked.into_iter().map(|(_, _, _, light)| light).collect()
}

/// Share of the far mist mix reached at the end of the mid distance band.
/// Kept identical to `MIST_MID_SHARE` in `assets/shaders/pbr.wgsl`.
pub const MIST_MID_SHARE: f32 = 0.60;

/// Band edges (metres) and maximum mix of the atmospheric mist.
///
/// The near band is clear, the mid band only reduces contrast and the far band
/// reaches [`Self::max_mix`] (the previous ramp saturated at ~97 m). The defaults
/// reproduce the previous single ramp (`clamp((z - 22) / 115, 0, 0.65)`) within a
/// few percent while making the two distance bands explicit for the art gate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosphereSettings {
    /// `[near_end, mid_end, far_end]` in metres.
    pub band_edges_m: [f32; 3],
    pub max_mix: f32,
}

impl Default for AtmosphereSettings {
    fn default() -> Self {
        Self {
            band_edges_m: [22.0, 70.0, 97.0],
            max_mix: 0.65,
        }
    }
}

impl AtmosphereSettings {
    /// Sunset CBD preset: the near street stays clear, the mid band is pushed
    /// out to the mid-rise line and the far band reaches the skyline towers
    /// (150-250 m), where a humid blue-slate veil separates the silhouettes
    /// instead of washing the whole canyon with a uniform mix.
    ///
    /// Kept as a named preset so [`Self::default`] stays bit-identical to the
    /// legacy ramp; the renderer can opt in through the integrator.
    pub const SUNSET_CBD: Self = Self {
        band_edges_m: [30.0, 95.0, 190.0],
        max_mix: 0.58,
    };

    /// Rejects NaN, unordered bands and out-of-range mixes. Bands keep at least a
    /// metre of separation so `smoothstep` never divides by zero.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let d = Self::default();
        let near = finite(self.band_edges_m[0], d.band_edges_m[0]).max(0.0);
        let mid = finite(self.band_edges_m[1], d.band_edges_m[1]).max(near + 1.0);
        let far = finite(self.band_edges_m[2], d.band_edges_m[2]).max(mid + 1.0);
        Self {
            band_edges_m: [near, mid, far],
            max_mix: finite(self.max_mix, d.max_mix).clamp(0.0, 1.0),
        }
    }

    /// Mist mix reached at the end of the mid band.
    pub fn mid_mix(self) -> f32 {
        self.sanitized().max_mix * MIST_MID_SHARE
    }

    /// CPU mirror of `mist_weight()` in `pbr.wgsl`, used by the unit tests and by
    /// telemetry. The shader reads the same three edges and maximum from the
    /// uniform, so the two cannot disagree on where the bands start.
    pub fn weight(self, view_z: f32) -> f32 {
        let s = self.sanitized();
        let [near, mid, far] = s.band_edges_m;
        let t_mid = smoothstep(near, mid, view_z);
        let t_far = smoothstep(mid, far, view_z);
        let mid_mix = s.max_mix * MIST_MID_SHARE;
        let low = mid_mix * t_mid;
        low + (s.max_mix - low) * t_far
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Procedural sky cloud-layer parameters.
///
/// Pure data mirroring the constants at the top of `assets/shaders/sky.wgsl`.
/// The shader currently carries the same defaults as `const`s; [`Self::uniforms`]
/// packs them into the two `vec4` slots a future `FrameUniforms` upload needs
/// (see the WS-P3A I4 patch request).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudSettings {
    /// FBM threshold where the cloud deck starts (0..1); higher is clearer sky.
    pub coverage: f32,
    /// Width of the coverage falloff; larger gives wispier, softer edges.
    pub softness: f32,
    /// Projection scale of the cloud plane; higher lifts the deck / finer cells.
    pub altitude_scale: f32,
    /// Maximum composite alpha of the deck.
    pub opacity: f32,
    /// Cloud-plane UV drift per second (slow wind).
    pub wind: [f32; 2],
    /// Gain on the warm sun-lit cloud rims.
    pub edge_warmth: f32,
    /// Strength of the horizon haze band.
    pub haze_band: f32,
}

impl Default for CloudSettings {
    fn default() -> Self {
        Self {
            coverage: 0.50,
            softness: 0.26,
            altitude_scale: 1.60,
            opacity: 0.82,
            wind: [0.0035, 0.0012],
            edge_warmth: 0.90,
            haze_band: 0.55,
        }
    }
}

impl CloudSettings {
    /// Clamps every field into its usable range and replaces non-finite values
    /// with the defaults, so a bad config can never blow up the cloud deck.
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            coverage: finite(self.coverage, d.coverage).clamp(0.0, 1.0),
            softness: finite(self.softness, d.softness).clamp(0.02, 0.60),
            altitude_scale: finite(self.altitude_scale, d.altitude_scale).clamp(0.3, 6.0),
            opacity: finite(self.opacity, d.opacity).clamp(0.0, 1.0),
            wind: [
                finite(self.wind[0], d.wind[0]).clamp(-0.5, 0.5),
                finite(self.wind[1], d.wind[1]).clamp(-0.5, 0.5),
            ],
            edge_warmth: finite(self.edge_warmth, d.edge_warmth).clamp(0.0, 2.0),
            haze_band: finite(self.haze_band, d.haze_band).clamp(0.0, 1.0),
        }
    }

    /// Packs into two `vec4`s:
    /// `[coverage, softness, altitude_scale, opacity]`,
    /// `[wind.x, wind.y, edge_warmth, haze_band]`.
    pub fn uniforms(self) -> ([f32; 4], [f32; 4]) {
        let c = self.sanitized();
        (
            [c.coverage, c.softness, c.altitude_scale, c.opacity],
            [c.wind[0], c.wind[1], c.edge_warmth, c.haze_band],
        )
    }
}

/// Face order used by [`StreetEnvCard::faces`].
pub const ENV_FACE_POS_X: usize = 0;
pub const ENV_FACE_NEG_X: usize = 1;
pub const ENV_FACE_POS_Y: usize = 2;
pub const ENV_FACE_NEG_Y: usize = 3;
pub const ENV_FACE_POS_Z: usize = 4;
pub const ENV_FACE_NEG_Z: usize = 5;

/// A baked, per-region street/sky environment card.
///
/// Six face colours are enough to describe "warm shelter on the left, cool sky
/// above, dark shopfronts below" without shipping a cubemap: the card is
/// projected to L0+L1 on the CPU ([`Self::bake_sh`]) and evaluated with three
/// multiplies in the shader. A region without a card leaves the uniform at zero,
/// which keeps the analytic sky reflection and is the only path the game uses
/// until art supplies district cards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreetEnvCard {
    pub faces: [Vec3; 6],
    /// Linear multiplier applied to every face (baked exposure of the card).
    pub intensity: f32,
}

impl StreetEnvCard {
    pub fn new(faces: [Vec3; 6], intensity: f32) -> Self {
        Self { faces, intensity }.sanitized()
    }

    /// Clamps NaN/negative radiance and the intensity range.
    pub fn sanitized(self) -> Self {
        let clean = |c: Vec3| {
            if c.is_finite() {
                c.max(Vec3::ZERO)
            } else {
                Vec3::ZERO
            }
        };
        Self {
            faces: self.faces.map(clean),
            intensity: if self.intensity.is_finite() {
                self.intensity.clamp(0.0, 4.0)
            } else {
                0.0
            },
        }
    }

    /// Projects the card to `[L0, L1_x, L1_y, L1_z]` RGB coefficients, stored as
    /// four `vec4` rows for the shader.
    pub fn bake_sh(self) -> [[f32; 4]; 4] {
        let c = self.sanitized();
        let i = c.intensity;
        let [px, nx, py, ny, pz, nz] = c.faces;
        let avg = (px + nx + py + ny + pz + nz) / 6.0;
        let l0 = avg * i;
        let lx = (px - nx) * 0.5 * i;
        let ly = (py - ny) * 0.5 * i;
        let lz = (pz - nz) * 0.5 * i;
        [
            [l0.x, l0.y, l0.z, 0.0],
            [lx.x, lx.y, lx.z, 0.0],
            [ly.x, ly.y, ly.z, 0.0],
            [lz.x, lz.y, lz.z, 0.0],
        ]
    }

    /// CPU evaluation of the baked card (same form as `eval_street_env`).
    pub fn eval(self, dir: Vec3) -> Vec3 {
        let sh = self.bake_sh();
        let l0 = Vec3::new(sh[0][0], sh[0][1], sh[0][2]);
        let lx = Vec3::new(sh[1][0], sh[1][1], sh[1][2]);
        let ly = Vec3::new(sh[2][0], sh[2][1], sh[2][2]);
        let lz = Vec3::new(sh[3][0], sh[3][1], sh[3][2]);
        (l0 + lx * dir.x + ly * dir.y + lz * dir.z).max(Vec3::ZERO)
    }
}

/// Opt-in diagnostic views (workstream I). Codes match `debug_params.x` in the
/// shaders; the composite pass skips tonemapping while one is active so the raw
/// shading input is visible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DebugView {
    #[default]
    Off,
    /// Surface roughness after grime/wet/parallax adjustments.
    Roughness,
    /// Masked emission only (letters, no housing).
    Emission,
    /// Shelter/cover: packed mask G combined with the roof occlusion map.
    Cover,
    /// Wet pool weight actually used for roughness/ripple mixing.
    WetPool,
    /// RGB = (geometric up, basin, cover).
    GeometricUp,
    /// Baked street environment card evaluated along the shading normal.
    StreetEnv,
}

impl DebugView {
    pub const ALL: [DebugView; 7] = [
        Self::Off,
        Self::Roughness,
        Self::Emission,
        Self::Cover,
        Self::WetPool,
        Self::GeometricUp,
        Self::StreetEnv,
    ];

    /// Value uploaded in `FrameUniforms.debug_params.x`.
    pub fn code(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Roughness => 1.0,
            Self::Emission => 2.0,
            Self::Cover => 3.0,
            Self::WetPool => 4.0,
            Self::GeometricUp => 5.0,
            Self::StreetEnv => 6.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Roughness => "ROUGHNESS",
            Self::Emission => "EMISSION",
            Self::Cover => "COVER",
            Self::WetPool => "WET POOL",
            Self::GeometricUp => "GEOMETRIC UP / BASIN",
            Self::StreetEnv => "STREET ENV",
        }
    }

    /// Parses a CLI/menu id. Unknown ids are rejected instead of silently
    /// switching the game into a debug view.
    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "" | "off" | "none" | "0" => Some(Self::Off),
            "rough" | "roughness" | "1" => Some(Self::Roughness),
            "emission" | "emit" | "sign" | "2" => Some(Self::Emission),
            "cover" | "shelter" | "roof" | "3" => Some(Self::Cover),
            "pool" | "wet" | "wetpool" | "4" => Some(Self::WetPool),
            "up" | "basin" | "geometric-up" | "5" => Some(Self::GeometricUp),
            "env" | "card" | "street-env" | "6" => Some(Self::StreetEnv),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atmosphere_defaults_match_the_legacy_ramp() {
        let a = AtmosphereSettings::default();
        assert_eq!(a.weight(0.0), 0.0);
        assert_eq!(a.weight(a.band_edges_m[0]), 0.0);
        assert!((a.weight(a.band_edges_m[2]) - 0.65).abs() < 1e-6);
        // Compared with the previous single ramp at three distances.
        for z in [45.0f32, 100.0, 130.0] {
            let legacy = ((z - 22.0) / 115.0).clamp(0.0, 0.65);
            assert!(
                (a.weight(z) - legacy).abs() < 0.03,
                "mist at {z} m: {} vs legacy {legacy}",
                a.weight(z)
            );
        }
        // Monotonic and bounded.
        let mut last = 0.0;
        for i in 0..200 {
            let w = a.weight(i as f32);
            assert!(w >= last - 1e-6 && w <= 0.65 + 1e-6);
            last = w;
        }
    }

    #[test]
    fn atmosphere_sanitises_unordered_bands() {
        let junk = AtmosphereSettings {
            band_edges_m: [80.0, 10.0, f32::NAN],
            max_mix: 9.0,
        }
        .sanitized();
        assert_eq!(junk.band_edges_m, [80.0, 81.0, 97.0]);
        assert_eq!(junk.max_mix, 1.0);
        assert!(junk.weight(200.0) <= 1.0);
        assert_eq!(junk.mid_mix(), MIST_MID_SHARE);
    }

    #[test]
    fn street_card_bake_is_linear_and_directional() {
        let uniform = StreetEnvCard::new([Vec3::splat(0.4); 6], 1.0);
        let sh = uniform.bake_sh();
        assert!((sh[0][0] - 0.4).abs() < 1e-6);
        for row in &sh[1..] {
            assert_eq!(&row[..3], &[0.0, 0.0, 0.0]);
        }

        let mut faces = [Vec3::splat(0.2); 6];
        faces[ENV_FACE_POS_Y] = Vec3::splat(1.0);
        let card = StreetEnvCard::new(faces, 1.0);
        assert!(card.eval(Vec3::Y).y > card.eval(Vec3::NEG_Y).y);

        let dim = StreetEnvCard::new(faces, 0.5);
        assert!((dim.eval(Vec3::Y).y - card.eval(Vec3::Y).y * 0.5).abs() < 1e-5);
        assert_eq!(StreetEnvCard::new(faces, f32::NAN).intensity, 0.0);
    }

    #[test]
    fn debug_views_round_trip_and_default_off() {
        assert_eq!(DebugView::default(), DebugView::Off);
        assert_eq!(DebugView::Off.code(), 0.0);
        for (i, view) in DebugView::ALL.iter().enumerate() {
            assert_eq!(view.code(), i as f32);
        }
        assert_eq!(DebugView::from_id("off"), Some(DebugView::Off));
        assert_eq!(DebugView::from_id(" 4 "), Some(DebugView::WetPool));
        assert_eq!(DebugView::from_id("street-env"), Some(DebugView::StreetEnv));
        assert_eq!(DebugView::from_id("bloom"), None);
    }

    #[test]
    fn sunset_cbd_preset_keeps_clear_near_band_and_long_far_reach() {
        let s = AtmosphereSettings::SUNSET_CBD.sanitized();
        assert_eq!(s, AtmosphereSettings::SUNSET_CBD);
        assert_eq!(s.weight(0.0), 0.0);
        assert_eq!(s.weight(s.band_edges_m[0]), 0.0);
        assert!(
            s.band_edges_m[2] >= 150.0,
            "far band must reach the tower line"
        );
        assert!(s.max_mix < AtmosphereSettings::default().max_mix);
        assert!((s.mid_mix() - s.max_mix * MIST_MID_SHARE).abs() < 1e-6);
        // Monotonic and bounded across the whole range.
        let mut last = 0.0;
        for i in 0..400 {
            let w = s.weight(i as f32);
            assert!(w >= last - 1e-6 && w <= s.max_mix + 1e-6);
            last = w;
        }
        // A skyline tower at 180 m sits in the far band, a street prop at 10 m is clear.
        assert!(s.weight(10.0) < 0.01);
        assert!(s.weight(180.0) > s.max_mix * 0.8);
    }

    #[test]
    fn cloud_settings_sanitise_and_pack_into_two_vec4s() {
        let d = CloudSettings::default();
        assert_eq!(d.sanitized(), d);
        let (a, b) = d.uniforms();
        assert_eq!(a, [d.coverage, d.softness, d.altitude_scale, d.opacity]);
        assert_eq!(b, [d.wind[0], d.wind[1], d.edge_warmth, d.haze_band]);

        let junk = CloudSettings {
            coverage: f32::NAN,
            softness: -3.0,
            altitude_scale: f32::INFINITY,
            opacity: 9.0,
            wind: [f32::NAN, 100.0],
            edge_warmth: -1.0,
            haze_band: 4.0,
        }
        .sanitized();
        assert_eq!(junk.coverage, d.coverage);
        assert_eq!(junk.softness, 0.02);
        assert_eq!(junk.altitude_scale, d.altitude_scale);
        assert_eq!(junk.opacity, 1.0);
        assert_eq!(junk.wind, [d.wind[0], 0.5]);
        assert_eq!(junk.edge_warmth, 0.0);
        assert_eq!(junk.haze_band, 1.0);
    }

    #[test]
    fn sky_shader_matches_cloud_defaults_and_has_haze_band() {
        let sky = include_str!("../../../assets/shaders/sky.wgsl");
        let d = CloudSettings::default();
        for (token, value) in [
            ("CLOUD_COVERAGE", d.coverage),
            ("CLOUD_SOFTNESS", d.softness),
            ("CLOUD_ALTITUDE_SCALE", d.altitude_scale),
            ("CLOUD_OPACITY", d.opacity),
            ("CLOUD_EDGE_WARMTH", d.edge_warmth),
            ("CLOUD_HAZE_BAND", d.haze_band),
        ] {
            let line = format!("const {token}: f32 = {value:.2};");
            assert!(sky.contains(&line), "sky.wgsl missing `{line}`");
        }
        let wind = format!("time_s * {:.4}, time_s * {:.4}", d.wind[0], d.wind[1]);
        assert!(sky.contains(&wind), "sky.wgsl wind drift missing `{wind}`");
        for token in [
            "sky_clouds(",
            "sky_cloud_density(",
            "dusk_sky",
            "sun_side",
            "haze_col",
            "grade_highlights.w",
        ] {
            assert!(sky.contains(token), "sky.wgsl is missing {token}");
        }
    }

    #[test]
    fn fog_and_shaft_shaders_carry_the_sunset_tuning_tokens() {
        let froxel = include_str!("../../../assets/shaders/froxel_volumetrics.wgsl");
        for token in [
            "FOG_PHASE_G_SCALE",
            "FOG_PHASE_G_MAX",
            "far_slate",
            "canyon_haze",
            "lamp_warm",
        ] {
            assert!(froxel.contains(token), "froxel shader is missing {token}");
        }
        let shafts = include_str!("../../../assets/shaders/sun_shafts.wgsl");
        for token in [
            "shaft_noise(",
            "smoothstep(0.9993, 0.99985, sd)",
            "csm_params.w",
            "dust",
            "warm_sun",
        ] {
            assert!(
                shafts.contains(token),
                "sun_shafts shader is missing {token}"
            );
        }
    }

    #[test]
    fn shaders_read_the_workstream_i_uniforms() {
        let common = include_str!("../../../assets/shaders/common.wgsl");
        for token in ["atmosphere", "debug_params", "street_env_sh"] {
            assert!(common.contains(token), "common.wgsl is missing {token}");
        }
        let pbr = include_str!("../../../assets/shaders/pbr.wgsl");
        for token in [
            "t_surface_mask",
            "emission_mask",
            "geo_up",
            "mist_weight(",
            "eval_street_env(",
            "MIST_MID_SHARE",
        ] {
            assert!(pbr.contains(token), "pbr.wgsl is missing {token}");
        }
        let composite = include_str!("../../../assets/shaders/post_tonemap_fxaa.wgsl");
        assert!(composite.contains("debug_params.x"));
        let grade = include_str!("../../../assets/shaders/post_grade.wgsl");
        assert!(grade.contains("debug_params.w"));
    }

    #[test]
    fn froxel_local_lights_use_anisotropic_phase_and_clamps() {
        let froxel = include_str!("../../../assets/shaders/froxel_volumetrics.wgsl");
        for token in [
            "LOCAL_LIGHT_PHASE_BASE",
            "LOCAL_LIGHT_PHASE_GAIN",
            "LOCAL_LIGHT_SCATTER_GAIN",
            "LOCAL_LIGHT_SAMPLE_MAX",
            "LOCAL_LIGHT_SCATTER_MAX",
            "local_scatter",
            "phase_l",
            "lamp_warm",
        ] {
            assert!(
                froxel.contains(token),
                "froxel_volumetrics.wgsl is missing {token}"
            );
        }
    }

    fn test_light(pos: [f32; 3], radius: f32, color: [f32; 3], intensity: f32) -> LocalLightGpu {
        LocalLightGpu {
            pos_radius: [pos[0], pos[1], pos[2], radius],
            color_int: [color[0], color[1], color[2], intensity],
        }
    }

    #[test]
    fn prioritize_hero_lights_filters_beyond_65m_and_invalid_entries() {
        let cam = Vec3::ZERO;
        let near = test_light([15.0, 2.0, 0.0], 14.0, [1.0, 0.85, 0.6], 3.0);
        let at_limit = test_light(
            [HERO_LIGHT_MAX_DIST_M, 0.0, 0.0],
            12.0,
            [0.2, 0.9, 1.0],
            5.0,
        );
        let beyond = test_light([65.5, 0.0, 0.0], 25.0, [1.0, 1.0, 1.0], 100.0);
        let nan_light = test_light([f32::NAN, 0.0, 0.0], 10.0, [1.0, 1.0, 1.0], 5.0);
        let zero_int = test_light([5.0, 0.0, 0.0], 10.0, [1.0, 1.0, 1.0], 0.0);
        let zero_rad = test_light([5.0, 0.0, 0.0], 0.0, [1.0, 1.0, 1.0], 5.0);

        let out = prioritize_hero_lights(
            &[beyond, nan_light, zero_int, zero_rad, at_limit, near],
            cam,
            8,
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].pos_radius, near.pos_radius);
        assert_eq!(out[1].pos_radius, at_limit.pos_radius);

        assert!(prioritize_hero_lights(&[near], cam, 0).is_empty());
        assert!(prioritize_hero_lights(&[], cam, 8).is_empty());
        assert!(prioritize_hero_lights(&[near], Vec3::splat(f32::NAN), 8).is_empty());
    }

    #[test]
    fn prioritize_hero_lights_ranks_practical_near_and_bright_clusters_first() {
        let cam = Vec3::ZERO;
        let streetlamp_near = test_light([10.0, 4.0, 0.0], 12.0, [1.0, 0.85, 0.65], 3.5);
        let neon_mid_bright = test_light([18.0, 6.0, 0.0], 20.0, [0.95, 0.15, 0.85], 12.0);
        let lantern_mid_dim = test_light([18.0, 3.0, 0.0], 12.0, [1.0, 0.28, 0.12], 1.5);
        let far_headlight = test_light([55.0, 1.0, 0.0], 18.0, [1.0, 0.96, 0.88], 6.0);

        let out = prioritize_hero_lights(
            &[
                far_headlight,
                lantern_mid_dim,
                neon_mid_bright,
                streetlamp_near,
            ],
            cam,
            2,
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].pos_radius, streetlamp_near.pos_radius);
        assert_eq!(out[1].pos_radius, neon_mid_bright.pos_radius);
    }

    #[test]
    fn prioritize_hero_lights_breaks_ties_deterministically_by_distance_then_index() {
        let cam = Vec3::ZERO;
        let a = test_light([0.0, 0.0, 10.0], 12.0, [1.0, 1.0, 1.0], 4.0);
        let b = test_light([10.0, 0.0, 0.0], 12.0, [1.0, 1.0, 1.0], 4.0);
        let out = prioritize_hero_lights(&[a, b], cam, 2);
        assert_eq!(out[0].pos_radius, a.pos_radius);
        assert_eq!(out[1].pos_radius, b.pos_radius);
    }
}
