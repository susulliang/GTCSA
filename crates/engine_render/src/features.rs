//! Wave 0 shared render-feature contract.
//!
//! Plain-data parameter blocks and the feature bitmask consumed by the
//! v0.3.1 render passes (SSR, planar reflections, TAA, decals, cinematic post).
//! Every struct is GPU-upload ready where its fields allow it (`#[repr(C)]`,
//! `Pod`/`Zeroable` for all-`f32`/`u32` layouts) and carries a `Default` that
//! keeps the legacy look (features disabled, neutral parameters).
//!
//! Field names are frozen by the v0.3.1 Wave 0 contract; later waves wire the
//! passes against these types without touching the preset table.

use crate::quality::QualitySettings;
use bytemuck::{Pod, Zeroable};

/// Screen-space reflection parameters. Defaults keep SSR disabled.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SsrParams {
    pub enabled: bool,
    pub half_res: bool,
    pub steps: u32,
    pub max_dist: f32,
    /// Reflection composite intensity (1.0 = physically scaled).
    pub intensity: f32,
}

impl Default for SsrParams {
    fn default() -> Self {
        Self {
            enabled: false,
            half_res: true,
            steps: 16,
            max_dist: 24.0,
            intensity: 1.0,
        }
    }
}

impl SsrParams {
    /// Clamps steps to `0..=64`, `max_dist` to `1..=200 m` and intensity to
    /// `0..=4`, replacing non-finite floats with their defaults.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            enabled: self.enabled,
            half_res: self.half_res,
            steps: self.steps.min(64),
            max_dist: finite(self.max_dist, 24.0).clamp(1.0, 200.0),
            intensity: finite(self.intensity, 1.0).clamp(0.0, 4.0),
        }
    }
}

/// Mirrored-camera planar reflection fallback for hero ground/glass planes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanarParams {
    pub enabled: bool,
    /// Reflection target resolution multiplier (`0.25..=1.0`).
    pub res_scale: f32,
    /// World-space Y of the mirror plane.
    pub plane_y: f32,
    /// Vertical extent (metres) the planar projection covers above the plane.
    pub height: f32,
}

impl Default for PlanarParams {
    fn default() -> Self {
        Self {
            enabled: false,
            res_scale: 0.5,
            plane_y: 0.0,
            height: 0.0,
        }
    }
}

impl PlanarParams {
    /// Clamps `res_scale` to `0.25..=1.0` and `height` to `0..=200 m`.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            enabled: self.enabled,
            res_scale: finite(self.res_scale, 0.5).clamp(0.25, 1.0),
            plane_y: finite(self.plane_y, 0.0),
            height: finite(self.height, 0.0).clamp(0.0, 200.0),
        }
    }
}

/// Temporal anti-aliasing parameters. Defaults keep TAA disabled.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaaParams {
    pub enabled: bool,
    /// History blend weight (`0..=1`).
    pub blend: f32,
    /// RCAS sharpen strength applied after resolve (`0..=2`).
    pub sharpen: f32,
}

impl Default for TaaParams {
    fn default() -> Self {
        Self {
            enabled: false,
            blend: 0.1,
            sharpen: 0.0,
        }
    }
}

impl TaaParams {
    /// Clamps `blend` to `0..=1` and `sharpen` to `0..=2`.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            enabled: self.enabled,
            blend: finite(self.blend, 0.1).clamp(0.0, 1.0),
            sharpen: finite(self.sharpen, 0.0).clamp(0.0, 2.0),
        }
    }
}

/// One projected decal instance uploaded to the decal pass.
///
/// All fields are `f32`, so the struct is `Pod` and can be cast directly into
/// an instance buffer. `atlas_rect` is `(u0, v0, du, dv)` in atlas UV space.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct DecalInstance {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 3],
    pub size: [f32; 2],
    pub atlas_rect: [f32; 4],
    pub rotation: f32,
    pub opacity: f32,
    pub roughness: f32,
}

impl Default for DecalInstance {
    fn default() -> Self {
        Self {
            pos: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            tangent: [1.0, 0.0, 0.0],
            size: [1.0, 1.0],
            atlas_rect: [0.0, 0.0, 1.0, 1.0],
            rotation: 0.0,
            opacity: 1.0,
            roughness: 1.0,
        }
    }
}

impl DecalInstance {
    /// Replaces non-finite components with defaults, forces non-negative size
    /// and clamps opacity/roughness to `0..=1`.
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let vec3 = |v: [f32; 3], fallback: [f32; 3]| {
            [
                finite(v[0], fallback[0]),
                finite(v[1], fallback[1]),
                finite(v[2], fallback[2]),
            ]
        };
        let vec4 = |v: [f32; 4], fallback: [f32; 4]| {
            [
                finite(v[0], fallback[0]),
                finite(v[1], fallback[1]),
                finite(v[2], fallback[2]),
                finite(v[3], fallback[3]),
            ]
        };
        Self {
            pos: vec3(self.pos, d.pos),
            normal: vec3(self.normal, d.normal),
            tangent: vec3(self.tangent, d.tangent),
            size: [
                finite(self.size[0], d.size[0]).max(0.0),
                finite(self.size[1], d.size[1]).max(0.0),
            ],
            atlas_rect: vec4(self.atlas_rect, d.atlas_rect),
            rotation: finite(self.rotation, 0.0),
            opacity: finite(self.opacity, 1.0).clamp(0.0, 1.0),
            roughness: finite(self.roughness, 1.0).clamp(0.0, 1.0),
        }
    }
}

/// GPU auto-exposure state: current exposure in EV stops plus the adaptive EV
/// window and user bias. All `f32`, so it is `Pod` for a uniform upload.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ExposureState {
    pub exposure: f32,
    pub ev_min: f32,
    pub ev_max: f32,
    pub bias: f32,
}

impl Default for ExposureState {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            ev_min: -8.0,
            ev_max: 8.0,
            bias: 0.0,
        }
    }
}

impl ExposureState {
    /// Replaces non-finite values with defaults, keeps `ev_min <= ev_max`,
    /// clamps bias to `-8..=8` and clamps exposure into the EV window.
    pub fn sanitized(self) -> Self {
        let d = Self::default();
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let mut ev_min = finite(self.ev_min, d.ev_min).clamp(-16.0, 16.0);
        let mut ev_max = finite(self.ev_max, d.ev_max).clamp(-16.0, 16.0);
        if ev_min > ev_max {
            std::mem::swap(&mut ev_min, &mut ev_max);
        }
        let exposure = finite(self.exposure, d.exposure).clamp(ev_min, ev_max);
        let bias = finite(self.bias, d.bias).clamp(-8.0, 8.0);
        Self {
            exposure,
            ev_min,
            ev_max,
            bias,
        }
    }
}

/// Depth-of-field parameters. Defaults keep DOF disabled.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DofParams {
    pub enabled: bool,
    /// Manual focus distance in metres.
    pub focus_dist: f32,
    /// Half-width of the in-focus band around `focus_dist` (metres).
    pub focus_range: f32,
    /// F-stop used for the circle-of-confusion scale.
    pub aperture: f32,
    /// Maximum circle of confusion in pixels.
    pub max_coc: f32,
}

impl Default for DofParams {
    fn default() -> Self {
        Self {
            enabled: false,
            focus_dist: 20.0,
            focus_range: 10.0,
            aperture: 2.8,
            max_coc: 4.0,
        }
    }
}

impl DofParams {
    /// Clamps focus distance to `0.1..=2000 m`, range to `0.1..=500 m`,
    /// aperture to `0.5..=32` and `max_coc` to `0..=32 px`.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            enabled: self.enabled,
            focus_dist: finite(self.focus_dist, 20.0).clamp(0.1, 2000.0),
            focus_range: finite(self.focus_range, 10.0).clamp(0.1, 500.0),
            aperture: finite(self.aperture, 2.8).clamp(0.5, 32.0),
            max_coc: finite(self.max_coc, 4.0).clamp(0.0, 32.0),
        }
    }
}

/// Camera/object motion blur parameters. Defaults keep motion blur disabled.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionBlurParams {
    pub enabled: bool,
    /// Shutter fraction of the frame interval (`0.5` = 180-degree shutter).
    pub shutter: f32,
    /// Maximum blur velocity in pixels, clamped for stability.
    pub max_velocity: f32,
}

impl Default for MotionBlurParams {
    fn default() -> Self {
        Self {
            enabled: false,
            shutter: 0.5,
            max_velocity: 64.0,
        }
    }
}

impl MotionBlurParams {
    /// Clamps `shutter` to `0..=1` and `max_velocity` to `0..=512 px`.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            enabled: self.enabled,
            shutter: finite(self.shutter, 0.5).clamp(0.0, 1.0),
            max_velocity: finite(self.max_velocity, 64.0).clamp(0.0, 512.0),
        }
    }
}

/// 3D LUT grade parameters. Defaults keep the LUT disabled (parametric grade
/// only, preserving the current look).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LutParams {
    pub enabled: bool,
    /// Blend weight between the parametric grade and the LUT (`0..=1`).
    pub strength: f32,
    /// Index into the per-time-of-day LUT table.
    pub lut_index: u32,
}

impl Default for LutParams {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 1.0,
            lut_index: 0,
        }
    }
}

impl LutParams {
    /// Clamps `strength` to `0..=1`, replacing non-finite values with `1.0`.
    pub fn sanitized(self) -> Self {
        let strength = if self.strength.is_finite() {
            self.strength
        } else {
            1.0
        };
        Self {
            enabled: self.enabled,
            strength: strength.clamp(0.0, 1.0),
            lut_index: self.lut_index,
        }
    }
}

/// Bitmask of the v0.3.1 render features derived from [`QualitySettings`].
///
/// Bits are frozen by the Wave 0 contract so later passes and shader-uniform
/// packing can rely on them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RenderFeatureFlags(pub u32);

impl RenderFeatureFlags {
    /// No features enabled (current v0.3.0 behaviour).
    pub const NONE: Self = Self(0);
    pub const SSR: Self = Self(1);
    pub const PLANAR: Self = Self(2);
    pub const TAA: Self = Self(4);
    pub const DECALS: Self = Self(8);
    pub const AUTO_EXPOSURE: Self = Self(16);
    pub const DOF: Self = Self(32);
    pub const MOTION_BLUR: Self = Self(64);
    pub const PHYSICAL_BLOOM: Self = Self(128);
    pub const HALATION: Self = Self(256);
    pub const LENS_DIRT: Self = Self(512);
    pub const CHROMATIC_ABERRATION: Self = Self(1024);

    /// Raw bits, suitable for uniform upload.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// `true` when no feature bit is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// `true` when every bit in `other` is also set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Derives the active feature set from the quality preset. Strength-based
    /// features (`halation`, `chromatic_aberration`) count as enabled when
    /// their strength is positive.
    pub fn from_quality(q: &QualitySettings) -> Self {
        let mut bits = 0u32;
        if q.ssr_enabled {
            bits |= Self::SSR.0;
        }
        if q.planar_reflections {
            bits |= Self::PLANAR.0;
        }
        if q.taa_enabled {
            bits |= Self::TAA.0;
        }
        if q.decal_enabled {
            bits |= Self::DECALS.0;
        }
        if q.auto_exposure {
            bits |= Self::AUTO_EXPOSURE.0;
        }
        if q.dof_enabled {
            bits |= Self::DOF.0;
        }
        if q.motion_blur_enabled {
            bits |= Self::MOTION_BLUR.0;
        }
        if q.bloom_physical {
            bits |= Self::PHYSICAL_BLOOM.0;
        }
        if q.halation > 0.0 {
            bits |= Self::HALATION.0;
        }
        if q.lens_dirt {
            bits |= Self::LENS_DIRT.0;
        }
        if q.chromatic_aberration > 0.0 {
            bits |= Self::CHROMATIC_ABERRATION.0;
        }
        Self(bits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quality::QualityPreset;

    #[test]
    fn defaults_are_sanitized_stable() {
        assert_eq!(SsrParams::default().sanitized(), SsrParams::default());
        assert_eq!(PlanarParams::default().sanitized(), PlanarParams::default());
        assert_eq!(TaaParams::default().sanitized(), TaaParams::default());
        assert_eq!(
            DecalInstance::default().sanitized(),
            DecalInstance::default()
        );
        assert_eq!(
            ExposureState::default().sanitized(),
            ExposureState::default()
        );
        assert_eq!(DofParams::default().sanitized(), DofParams::default());
        assert_eq!(
            MotionBlurParams::default().sanitized(),
            MotionBlurParams::default()
        );
        assert_eq!(LutParams::default().sanitized(), LutParams::default());
    }

    #[test]
    fn defaults_disable_every_feature() {
        assert!(!SsrParams::default().enabled);
        assert!(!PlanarParams::default().enabled);
        assert!(!TaaParams::default().enabled);
        assert!(!DofParams::default().enabled);
        assert!(!MotionBlurParams::default().enabled);
        assert!(!LutParams::default().enabled);
    }

    #[test]
    fn sanitized_replaces_non_finite_and_clamps_ranges() {
        let ssr = SsrParams {
            enabled: true,
            half_res: false,
            steps: 500,
            max_dist: f32::NAN,
            intensity: -3.0,
        }
        .sanitized();
        assert_eq!(
            ssr,
            SsrParams {
                enabled: true,
                half_res: false,
                steps: 64,
                max_dist: 24.0,
                intensity: 0.0,
            }
        );

        let planar = PlanarParams {
            enabled: true,
            res_scale: f32::INFINITY,
            plane_y: f32::NAN,
            height: -5.0,
        }
        .sanitized();
        assert_eq!(planar.res_scale, 0.5);
        assert_eq!(planar.plane_y, 0.0);
        assert_eq!(planar.height, 0.0);

        let taa = TaaParams {
            enabled: true,
            blend: 2.0,
            sharpen: f32::NAN,
        }
        .sanitized();
        assert_eq!(taa.blend, 1.0);
        assert_eq!(taa.sharpen, 0.0);

        let dof = DofParams {
            enabled: true,
            focus_dist: 0.0,
            focus_range: f32::NAN,
            aperture: 99.0,
            max_coc: -1.0,
        }
        .sanitized();
        assert_eq!(dof.focus_dist, 0.1);
        assert_eq!(dof.focus_range, 10.0);
        assert_eq!(dof.aperture, 32.0);
        assert_eq!(dof.max_coc, 0.0);

        let mb = MotionBlurParams {
            enabled: true,
            shutter: f32::NAN,
            max_velocity: 10_000.0,
        }
        .sanitized();
        assert_eq!(mb.shutter, 0.5);
        assert_eq!(mb.max_velocity, 512.0);

        let lut = LutParams {
            enabled: true,
            strength: f32::NAN,
            lut_index: 2,
        }
        .sanitized();
        assert_eq!(lut.strength, 1.0);
        assert_eq!(lut.lut_index, 2);
        assert_eq!(
            LutParams {
                strength: 5.0,
                ..lut
            }
            .sanitized()
            .strength,
            1.0
        );
    }

    #[test]
    fn decal_and_exposure_sanitisation() {
        let d = DecalInstance {
            pos: [f32::NAN, 1.0, 2.0],
            normal: [f32::INFINITY, f32::NAN, f32::NAN],
            tangent: [f32::NAN, f32::NAN, f32::NAN],
            size: [-1.0, f32::NAN],
            atlas_rect: [f32::NAN, f32::NAN, f32::NAN, f32::NAN],
            rotation: f32::NAN,
            opacity: 2.0,
            roughness: -1.0,
        }
        .sanitized();
        assert_eq!(d.pos, [0.0, 1.0, 2.0]);
        assert_eq!(d.normal, [0.0, 1.0, 0.0]);
        assert_eq!(d.tangent, [1.0, 0.0, 0.0]);
        assert_eq!(d.size, [0.0, 1.0]);
        assert_eq!(d.atlas_rect, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(d.rotation, 0.0);
        assert_eq!(d.opacity, 1.0);
        assert_eq!(d.roughness, 0.0);

        let e = ExposureState {
            exposure: f32::NAN,
            ev_min: 4.0,
            ev_max: -4.0,
            bias: 99.0,
        }
        .sanitized();
        assert_eq!(e.ev_min, -4.0);
        assert_eq!(e.ev_max, 4.0);
        assert_eq!(e.exposure, 0.0);
        assert_eq!(e.bias, 8.0);

        let clamped = ExposureState {
            exposure: 100.0,
            ev_min: -2.0,
            ev_max: 2.0,
            bias: -99.0,
        }
        .sanitized();
        assert_eq!(clamped.exposure, 2.0);
        assert_eq!(clamped.bias, -8.0);
    }

    #[test]
    fn gpu_struct_layouts_are_tight() {
        assert_eq!(std::mem::size_of::<DecalInstance>(), 18 * 4);
        assert_eq!(std::mem::size_of::<ExposureState>(), 4 * 4);
        // Casting must be sound for Pod types.
        let d = DecalInstance::default();
        let bytes: &[u8] = bytemuck::bytes_of(&d);
        assert_eq!(bytes.len(), std::mem::size_of::<DecalInstance>());
    }

    #[test]
    fn feature_flags_match_preset_defaults() {
        // v0.3.1 Wave 2/4 (I2/I4): Performance keeps every feature off; Standard
        // enables SSR + planar + decals + auto-exposure + physical bloom + CA;
        // Ultra adds motion blur + halation + lens dirt (DOF is opt-in only
        // since the v0.3.1 hotfix). TAA stays off in every preset until its
        // perf gate passes.
        let perf = RenderFeatureFlags::from_quality(&QualityPreset::Performance.settings());
        assert_eq!(perf, RenderFeatureFlags::NONE);
        assert!(perf.is_empty());
        assert_eq!(perf.bits(), 0);
        assert!(perf.contains(RenderFeatureFlags::NONE));
        let standard_bits = 1 | 2 | 8 | 16 | 128 | 1024;
        let standard = RenderFeatureFlags(standard_bits);
        let ultra = RenderFeatureFlags(standard_bits | 64 | 256 | 512);
        for (preset, expected) in [
            (QualityPreset::Standard, standard),
            (QualityPreset::Ultra, ultra),
        ] {
            let flags = RenderFeatureFlags::from_quality(&preset.settings());
            assert_eq!(flags, expected, "{preset:?}");
            assert_eq!(flags.bits(), expected.bits(), "{preset:?}");
            assert!(!flags.contains(RenderFeatureFlags::TAA), "{preset:?}");
            assert!(
                flags.contains(RenderFeatureFlags::AUTO_EXPOSURE),
                "{preset:?}"
            );
            assert!(
                flags.contains(RenderFeatureFlags::PHYSICAL_BLOOM),
                "{preset:?}"
            );
            assert!(
                flags.contains(RenderFeatureFlags::CHROMATIC_ABERRATION),
                "{preset:?}"
            );
            assert!(flags.contains(RenderFeatureFlags::NONE));
        }
        let ultra_flags = RenderFeatureFlags::from_quality(&QualityPreset::Ultra.settings());
        assert!(!ultra_flags.contains(RenderFeatureFlags::DOF));
        assert!(ultra_flags.contains(RenderFeatureFlags::MOTION_BLUR));
        assert!(ultra_flags.contains(RenderFeatureFlags::HALATION));
        assert!(ultra_flags.contains(RenderFeatureFlags::LENS_DIRT));
        let standard_flags = RenderFeatureFlags::from_quality(&QualityPreset::Standard.settings());
        assert!(!standard_flags.contains(RenderFeatureFlags::DOF));
        assert!(!standard_flags.contains(RenderFeatureFlags::MOTION_BLUR));
        assert!(!standard_flags.contains(RenderFeatureFlags::HALATION));
        assert!(!standard_flags.contains(RenderFeatureFlags::LENS_DIRT));
    }

    #[test]
    fn feature_flags_map_each_quality_field_to_its_bit() {
        // Start from Performance (all P1 features off) so each toggle is isolated.
        let base = QualityPreset::Performance.settings();

        let cases: [(QualitySettings, RenderFeatureFlags, u32); 11] = [
            (
                QualitySettings {
                    ssr_enabled: true,
                    ..base
                },
                RenderFeatureFlags::SSR,
                1,
            ),
            (
                QualitySettings {
                    planar_reflections: true,
                    ..base
                },
                RenderFeatureFlags::PLANAR,
                2,
            ),
            (
                QualitySettings {
                    taa_enabled: true,
                    ..base
                },
                RenderFeatureFlags::TAA,
                4,
            ),
            (
                QualitySettings {
                    decal_enabled: true,
                    ..base
                },
                RenderFeatureFlags::DECALS,
                8,
            ),
            (
                QualitySettings {
                    auto_exposure: true,
                    ..base
                },
                RenderFeatureFlags::AUTO_EXPOSURE,
                16,
            ),
            (
                QualitySettings {
                    dof_enabled: true,
                    ..base
                },
                RenderFeatureFlags::DOF,
                32,
            ),
            (
                QualitySettings {
                    motion_blur_enabled: true,
                    ..base
                },
                RenderFeatureFlags::MOTION_BLUR,
                64,
            ),
            (
                QualitySettings {
                    bloom_physical: true,
                    ..base
                },
                RenderFeatureFlags::PHYSICAL_BLOOM,
                128,
            ),
            (
                QualitySettings {
                    halation: 0.5,
                    ..base
                },
                RenderFeatureFlags::HALATION,
                256,
            ),
            (
                QualitySettings {
                    lens_dirt: true,
                    ..base
                },
                RenderFeatureFlags::LENS_DIRT,
                512,
            ),
            (
                QualitySettings {
                    chromatic_aberration: 0.05,
                    ..base
                },
                RenderFeatureFlags::CHROMATIC_ABERRATION,
                1024,
            ),
        ];

        for (settings, expected, bit) in cases {
            let flags = RenderFeatureFlags::from_quality(&settings);
            assert_eq!(flags, expected);
            assert_eq!(flags.bits(), bit);
            assert!(flags.contains(expected));
            // The empty set is a subset of every flag set.
            assert!(flags.contains(RenderFeatureFlags::NONE));
        }
    }

    #[test]
    fn feature_flags_combine_and_contains_is_subset() {
        let q = QualitySettings {
            ssr_enabled: true,
            taa_enabled: true,
            halation: 0.25,
            ..QualityPreset::Ultra.settings()
        };
        let flags = RenderFeatureFlags::from_quality(&q);
        // Ultra enables SSR + planar + decals + auto-exposure + physical bloom +
        // CA + motion blur + halation + lens dirt; TAA is added on top. DOF is
        // opt-in only (v0.3.1 hotfix).
        assert_eq!(
            flags.bits(),
            1 | 2 | 8 | 16 | 64 | 128 | 256 | 512 | 1024 | 4
        );
        assert!(flags.contains(RenderFeatureFlags::SSR));
        assert!(flags.contains(RenderFeatureFlags::TAA));
        assert!(flags.contains(RenderFeatureFlags::HALATION));
        assert!(flags.contains(RenderFeatureFlags::PLANAR));
        assert!(flags.contains(RenderFeatureFlags::DECALS));
        assert!(!flags.contains(RenderFeatureFlags::DOF));
        assert!(flags.contains(RenderFeatureFlags::MOTION_BLUR));
        assert!(flags.contains(RenderFeatureFlags::LENS_DIRT));
        // Zero-strength strength features stay off.
        let zero = QualitySettings {
            halation: 0.0,
            chromatic_aberration: 0.0,
            ..q
        };
        let zf = RenderFeatureFlags::from_quality(&zero);
        assert!(!zf.contains(RenderFeatureFlags::HALATION));
        assert!(!zf.contains(RenderFeatureFlags::CHROMATIC_ABERRATION));
        assert!(!zf.contains(RenderFeatureFlags::DOF));
    }
}
