//! Data-driven render quality presets.
//!
//! The preset table is the single source of truth for every quality knob in the
//! renderer. `QualitySettings` is plain data: it can be validated, compared and
//! unit-tested without a GPU. `Renderer::apply_quality` consumes it and rebuilds
//! only the GPU resources that actually changed, so switching presets never
//! restarts the process.

use std::sync::atomic::{AtomicU8, Ordering};

/// Player-facing quality presets, ordered from cheapest to heaviest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QualityPreset {
    Performance,
    #[default]
    Standard,
    Ultra,
}

impl QualityPreset {
    pub const ALL: [QualityPreset; 3] = [Self::Performance, Self::Standard, Self::Ultra];

    pub fn label(self) -> &'static str {
        match self {
            Self::Performance => "PERFORMANCE",
            Self::Standard => "STANDARD",
            Self::Ultra => "ULTRA",
        }
    }

    /// Short summary shown under the preset row in the menus.
    pub fn summary(self) -> &'static str {
        match self {
            Self::Performance => "0.75X RENDER - 2 CSM 1024 HARD - NO GTAO - FXAA OFF + RCAS",
            Self::Standard => "NATIVE - 4 CSM 1536 4-TAP - 4X2 GTAO - 5-MIP BLOOM - FXAA + RCAS",
            Self::Ultra => "NATIVE - 4 CSM 2048 9-TAP SOFT - 6X3 BILATERAL GTAO - FULL SHAFTS",
        }
    }

    /// Parses the `--quality` CLI value and menu-safe aliases.
    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "performance" | "perf" | "low" => Some(Self::Performance),
            "standard" | "default" | "medium" | "med" => Some(Self::Standard),
            "ultra" | "high" => Some(Self::Ultra),
            _ => None,
        }
    }

    /// Cycles the preset. `direction` is expected to be `-1` or `1`; `0` is a no-op.
    pub fn cycle(self, direction: i32) -> Self {
        if direction == 0 {
            return self;
        }
        let idx = Self::ALL.iter().position(|p| *p == self).unwrap_or(1) as i32;
        Self::ALL[(idx + direction.signum()).rem_euclid(Self::ALL.len() as i32) as usize]
    }

    pub fn next(self) -> Self {
        self.cycle(1)
    }

    /// Value uploaded to the menus and logs.
    pub fn code(self) -> u32 {
        match self {
            Self::Performance => 0,
            Self::Standard => 1,
            Self::Ultra => 2,
        }
    }

    /// The exact preset table. Keep this in sync with the design spec.
    pub fn settings(self) -> QualitySettings {
        match self {
            Self::Performance => QualitySettings {
                render_scale: 0.75,
                csm_cascades: 2,
                csm_resolution: 1024,
                csm_pcf_taps: 1,
                csm_soft_pcf: false,
                gtao_enabled: false,
                gtao_directions: 4,
                gtao_steps: 2,
                gtao_bilateral: false,
                contact_shadow_steps: 0,
                bloom_mips: 3,
                bloom_scatter: 0.0,
                volumetric_steps: 12,
                volumetric_local_lights: 2,
                shaft_steps: 0,
                particle_fraction: 0.30,
                debris_cap: 64,
                fxaa: false,
                rcas: true,
                lod_bias: 0.70,
                high_res_tex_radius: 55.0,
                ssr_enabled: false,
                ssr_half_res: true,
                ssr_steps: 16,
                ssr_max_dist: 24.0,
                planar_reflections: false,
                planar_res_scale: 0.5,
                taa_enabled: false,
                taa_blend: 0.1,
                decal_enabled: false,
                decal_capacity: 256,
                auto_exposure: false,
                exposure_bias: 0.0,
                dof_enabled: false,
                motion_blur_enabled: false,
                motion_blur_shutter: 0.5,
                bloom_physical: false,
                halation: 0.0,
                lens_dirt: false,
                chromatic_aberration: 0.0,
            },
            Self::Standard => QualitySettings {
                render_scale: 1.0,
                csm_cascades: 4,
                csm_resolution: 1536,
                csm_pcf_taps: 4,
                csm_soft_pcf: false,
                gtao_enabled: true,
                gtao_directions: 4,
                gtao_steps: 2,
                gtao_bilateral: false,
                contact_shadow_steps: 6,
                bloom_mips: 5,
                bloom_scatter: 0.0,
                volumetric_steps: 24,
                volumetric_local_lights: 4,
                shaft_steps: 16,
                particle_fraction: 0.70,
                debris_cap: 140,
                fxaa: true,
                rcas: true,
                lod_bias: 1.0,
                high_res_tex_radius: 95.0,
                ssr_enabled: true,
                ssr_half_res: true,
                ssr_steps: 16,
                ssr_max_dist: 24.0,
                planar_reflections: true,
                planar_res_scale: 0.5,
                taa_enabled: false,
                taa_blend: 0.1,
                decal_enabled: true,
                decal_capacity: 1600,
                auto_exposure: true,
                exposure_bias: 0.0,
                dof_enabled: false,
                motion_blur_enabled: false,
                motion_blur_shutter: 0.5,
                bloom_physical: true,
                halation: 0.0,
                lens_dirt: false,
                chromatic_aberration: 0.15,
            },
            Self::Ultra => QualitySettings {
                render_scale: 1.0,
                csm_cascades: 4,
                csm_resolution: 2048,
                csm_pcf_taps: 9,
                csm_soft_pcf: true,
                gtao_enabled: true,
                gtao_directions: 6,
                gtao_steps: 3,
                gtao_bilateral: true,
                contact_shadow_steps: 10,
                bloom_mips: 5,
                bloom_scatter: 1.0,
                volumetric_steps: 36,
                volumetric_local_lights: 8,
                shaft_steps: 24,
                particle_fraction: 1.0,
                debris_cap: 220,
                fxaa: true,
                rcas: true,
                lod_bias: 1.35,
                high_res_tex_radius: 150.0,
                ssr_enabled: true,
                ssr_half_res: true,
                ssr_steps: 24,
                ssr_max_dist: 32.0,
                planar_reflections: true,
                planar_res_scale: 0.75,
                taa_enabled: false,
                taa_blend: 0.1,
                decal_enabled: true,
                decal_capacity: 3400,
                auto_exposure: true,
                exposure_bias: 0.0,
                // v0.3.1 hotfix: DOF is opt-in only; the gameplay camera
                // (3 m behind the player) blurred everything with the old
                // 20 m / 10 m focus band.
                dof_enabled: false,
                motion_blur_enabled: true,
                motion_blur_shutter: 0.5,
                bloom_physical: true,
                halation: 0.35,
                lens_dirt: true,
                chromatic_aberration: 0.15,
            },
        }
    }
}

/// Every renderer knob driven by a preset.
///
/// Field meanings:
/// - `render_scale`: internal render resolution multiplier; the grade pass
///   bilinearly upscales to the swapchain.
/// - `csm_*`: cascade count, shadow-map resolution, PCF tap count and the extra
///   soft-PCF tap radius.
/// - `gtao_*`: half-res GTAO directions/steps and whether the blur is bilateral.
/// - `contact_shadow_steps`: screen-space contact shadow ray-march steps.
/// - `bloom_mips` / `bloom_scatter`: Dual-Kawase chain length and upsample spread.
/// - `volumetric_steps` / `volumetric_local_lights`: froxel ray-march steps and
///   how many dynamic local lights contribute shafts (8 = full).
/// - `particle_fraction`: share of `SNOW_PARTICLES` drawn.
/// - `debris_cap`: engine_physics debris chunk budget.
/// - `fxaa` / `rcas`: LDR anti-aliasing and sharpening.
/// - `lod_bias`: scales every LOD switch distance and the prop distance tiers
///   (`0.70` performance .. `1.35` ultra). Buildings keep their hard `1,400 m`
///   horizon so a high preset can never request unstreamed geometry.
/// - `high_res_tex_radius`: proximity radius (metres) inside which a streamable
///   material is promoted from its always-resident `128 x 128` mips to the
///   streamed high-resolution channel set.
/// - `ssr_*`: screen-space reflection toggle, half-res toggle, ray-march step
///   budget and maximum ray distance (metres).
/// - `planar_reflections` / `planar_res_scale`: mirrored-camera planar fallback
///   toggle and its resolution multiplier.
/// - `taa_enabled` / `taa_blend`: temporal AA toggle and history blend weight.
/// - `decal_enabled` / `decal_capacity`: projected decal layer toggle and
///   per-frame instance budget.
/// - `auto_exposure` / `exposure_bias`: GPU luminance adaptation toggle and EV
///   bias in stops.
/// - `dof_enabled`: depth-of-field toggle (focus range/aperture live in
///   [`crate::features::DofParams`]).
/// - `motion_blur_enabled` / `motion_blur_shutter`: camera/object motion blur
///   toggle and shutter fraction (0.5 = 180 degrees).
/// - `bloom_physical` / `halation` / `lens_dirt`: physical energy-conserving
///   bloom toggle, halation strength and lens-dirt toggle.
/// - `chromatic_aberration`: edge-weighted chromatic aberration strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualitySettings {
    pub render_scale: f32,
    pub csm_cascades: u32,
    pub csm_resolution: u32,
    pub csm_pcf_taps: u32,
    pub csm_soft_pcf: bool,
    pub gtao_enabled: bool,
    pub gtao_directions: u32,
    pub gtao_steps: u32,
    pub gtao_bilateral: bool,
    pub contact_shadow_steps: u32,
    pub bloom_mips: u32,
    pub bloom_scatter: f32,
    pub volumetric_steps: u32,
    pub volumetric_local_lights: u32,
    /// Screen-space sun-shaft taps for the quarter-res godray pass (0 disables it).
    /// Quarter resolution keeps 16 taps inside the old bloom budget.
    pub shaft_steps: u32,
    pub particle_fraction: f32,
    pub debris_cap: u32,
    pub fxaa: bool,
    pub rcas: bool,
    pub lod_bias: f32,
    pub high_res_tex_radius: f32,
    /// Screen-space reflections (Wave 2+; off in Wave 0 preserves the old look).
    pub ssr_enabled: bool,
    /// Trace SSR at half resolution (full-res upsample).
    pub ssr_half_res: bool,
    /// SSR ray-march step budget (`0..=64`).
    pub ssr_steps: u32,
    /// Maximum SSR ray distance in metres.
    pub ssr_max_dist: f32,
    /// Mirrored-camera planar reflection fallback for hero ground/glass planes.
    pub planar_reflections: bool,
    /// Planar reflection target resolution multiplier (`0.25..=1.0`).
    pub planar_res_scale: f32,
    /// Temporal anti-aliasing (perf-gated in Wave 2).
    pub taa_enabled: bool,
    /// TAA history blend weight (`0..=1`; higher = more responsive, less stable).
    pub taa_blend: f32,
    /// Projected decal layer toggle.
    pub decal_enabled: bool,
    /// Per-frame decal instance budget.
    pub decal_capacity: u32,
    /// GPU luminance histogram auto-exposure toggle.
    pub auto_exposure: bool,
    /// Exposure compensation in EV stops.
    pub exposure_bias: f32,
    /// Depth-of-field toggle.
    pub dof_enabled: bool,
    /// Camera/object motion blur toggle.
    pub motion_blur_enabled: bool,
    /// Motion blur shutter fraction (`0.5` = 180-degree shutter).
    pub motion_blur_shutter: f32,
    /// Physical energy-conserving bloom toggle.
    pub bloom_physical: bool,
    /// Halation (red-orange highlight fringe) strength.
    pub halation: f32,
    /// Lens-dirt bloom-mask overlay toggle.
    pub lens_dirt: bool,
    /// Edge-weighted chromatic aberration strength.
    pub chromatic_aberration: f32,
}

impl Default for QualitySettings {
    fn default() -> Self {
        QualityPreset::Standard.settings()
    }
}

impl QualitySettings {
    /// Clamps untrusted/user-facing values into ranges the shaders and GPU
    /// resources can honour. Presets already satisfy this, but a future settings
    /// file or a partial CLI override can feed arbitrary numbers.
    pub fn clamped(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            render_scale: finite(self.render_scale, 1.0).clamp(0.5, 1.0),
            csm_cascades: self.csm_cascades.clamp(1, 4),
            csm_resolution: self.csm_resolution.clamp(512, 4096),
            csm_pcf_taps: nearest_taps(self.csm_pcf_taps),
            csm_soft_pcf: self.csm_soft_pcf,
            gtao_enabled: self.gtao_enabled,
            gtao_directions: self.gtao_directions.clamp(1, 6),
            gtao_steps: self.gtao_steps.clamp(1, 4),
            gtao_bilateral: self.gtao_bilateral,
            contact_shadow_steps: self.contact_shadow_steps.clamp(0, 10),
            // The anamorphic streak reads bloom mip 2, so the chain needs >= 3 mips.
            bloom_mips: self.bloom_mips.clamp(3, 5),
            bloom_scatter: finite(self.bloom_scatter, 0.0).clamp(0.0, 1.0),
            volumetric_steps: self.volumetric_steps.clamp(4, 48),
            volumetric_local_lights: self.volumetric_local_lights.clamp(0, 8),
            shaft_steps: self.shaft_steps.min(32),
            particle_fraction: finite(self.particle_fraction, 1.0).clamp(0.0, 1.0),
            debris_cap: self.debris_cap.clamp(0, 512),
            fxaa: self.fxaa,
            rcas: self.rcas,
            lod_bias: finite(self.lod_bias, 1.0).clamp(0.5, 2.0),
            high_res_tex_radius: finite(self.high_res_tex_radius, 95.0).clamp(0.0, 400.0),
            ssr_enabled: self.ssr_enabled,
            ssr_half_res: self.ssr_half_res,
            ssr_steps: self.ssr_steps.min(64),
            ssr_max_dist: finite(self.ssr_max_dist, 24.0).clamp(1.0, 200.0),
            planar_reflections: self.planar_reflections,
            planar_res_scale: finite(self.planar_res_scale, 0.5).clamp(0.25, 1.0),
            taa_enabled: self.taa_enabled,
            taa_blend: finite(self.taa_blend, 0.1).clamp(0.0, 1.0),
            decal_enabled: self.decal_enabled,
            decal_capacity: self.decal_capacity.min(4096),
            auto_exposure: self.auto_exposure,
            exposure_bias: finite(self.exposure_bias, 0.0).clamp(-8.0, 8.0),
            dof_enabled: self.dof_enabled,
            motion_blur_enabled: self.motion_blur_enabled,
            motion_blur_shutter: finite(self.motion_blur_shutter, 0.5).clamp(0.0, 1.0),
            bloom_physical: self.bloom_physical,
            halation: finite(self.halation, 0.0).clamp(0.0, 2.0),
            lens_dirt: self.lens_dirt,
            chromatic_aberration: finite(self.chromatic_aberration, 0.0).clamp(0.0, 1.0),
        }
    }

    /// Which subsystems must be reconfigured when moving from `self` to `next`.
    pub fn change_to(&self, next: &QualitySettings) -> QualityChange {
        QualityChange {
            shadows: self.csm_cascades != next.csm_cascades
                || self.csm_resolution != next.csm_resolution
                || self.csm_pcf_taps != next.csm_pcf_taps
                || self.csm_soft_pcf != next.csm_soft_pcf,
            post: self.render_scale != next.render_scale
                || self.gtao_enabled != next.gtao_enabled
                || self.gtao_directions != next.gtao_directions
                || self.gtao_steps != next.gtao_steps
                || self.gtao_bilateral != next.gtao_bilateral
                || self.contact_shadow_steps != next.contact_shadow_steps
                || self.bloom_mips != next.bloom_mips
                || self.bloom_scatter != next.bloom_scatter
                || self.fxaa != next.fxaa
                || self.rcas != next.rcas
                || self.bloom_physical != next.bloom_physical
                || self.halation != next.halation
                || self.lens_dirt != next.lens_dirt
                || self.chromatic_aberration != next.chromatic_aberration
                || self.auto_exposure != next.auto_exposure
                || self.exposure_bias != next.exposure_bias
                || self.dof_enabled != next.dof_enabled
                || self.motion_blur_enabled != next.motion_blur_enabled
                || self.motion_blur_shutter != next.motion_blur_shutter
                || self.taa_enabled != next.taa_enabled
                || self.taa_blend != next.taa_blend,
            volumetrics: self.volumetric_steps != next.volumetric_steps
                || self.volumetric_local_lights != next.volumetric_local_lights,
            weather: self.particle_fraction != next.particle_fraction,
            debris: self.debris_cap != next.debris_cap,
            features: self.ssr_enabled != next.ssr_enabled
                || self.ssr_half_res != next.ssr_half_res
                || self.ssr_steps != next.ssr_steps
                || self.ssr_max_dist != next.ssr_max_dist
                || self.planar_reflections != next.planar_reflections
                || self.planar_res_scale != next.planar_res_scale
                || self.decal_enabled != next.decal_enabled
                || self.decal_capacity != next.decal_capacity,
        }
    }

    /// Internal render resolution for a swapchain size.
    pub fn render_size(self, width: u32, height: u32) -> (u32, u32) {
        let scale = self.render_scale.clamp(0.5, 1.0);
        (
            ((width as f32 * scale).round() as u32).max(1),
            ((height as f32 * scale).round() as u32).max(1),
        )
    }
}

/// Subsystems that need work after a hot-swap. Pure data so the mapping can be
/// tested without a GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QualityChange {
    pub shadows: bool,
    pub post: bool,
    pub volumetrics: bool,
    pub weather: bool,
    pub debris: bool,
    /// SSR / planar / decal pass toggles or budgets changed.
    pub features: bool,
}

impl QualityChange {
    pub fn any(self) -> bool {
        self.shadows
            || self.post
            || self.volumetrics
            || self.weather
            || self.debris
            || self.features
    }
}

// ---------------------------------------------------------------------------
// CLI feature overrides (v0.3.1 I2)
// ---------------------------------------------------------------------------

/// Tri-state CLI override for one feature: unset keeps the preset value.
/// Stored as process-wide atomics so `app/boot.rs` can parse `--ssr`/`--no-ssr`
/// style flags without threading new fields through `GameApp`.
const OVERRIDE_UNSET: u8 = 0;
const OVERRIDE_ON: u8 = 1;
const OVERRIDE_OFF: u8 = 2;

static CLI_SSR: AtomicU8 = AtomicU8::new(OVERRIDE_UNSET);
static CLI_PLANAR: AtomicU8 = AtomicU8::new(OVERRIDE_UNSET);
static CLI_TAA: AtomicU8 = AtomicU8::new(OVERRIDE_UNSET);
static CLI_DECALS: AtomicU8 = AtomicU8::new(OVERRIDE_UNSET);

fn encode_override(value: Option<bool>) -> u8 {
    match value {
        None => OVERRIDE_UNSET,
        Some(true) => OVERRIDE_ON,
        Some(false) => OVERRIDE_OFF,
    }
}

fn decode_override(raw: u8) -> Option<bool> {
    match raw {
        OVERRIDE_ON => Some(true),
        OVERRIDE_OFF => Some(false),
        _ => None,
    }
}

/// Registers the CLI verification overrides for the P1 features
/// (`--ssr`/`--no-ssr`, `--planar`/`--no-planar`, `--taa`/`--no-taa`,
/// `--decals`/`--no-decals`). `None` leaves the preset value untouched.
pub fn set_feature_overrides(
    ssr: Option<bool>,
    planar: Option<bool>,
    taa: Option<bool>,
    decals: Option<bool>,
) {
    CLI_SSR.store(encode_override(ssr), Ordering::Relaxed);
    CLI_PLANAR.store(encode_override(planar), Ordering::Relaxed);
    CLI_TAA.store(encode_override(taa), Ordering::Relaxed);
    CLI_DECALS.store(encode_override(decals), Ordering::Relaxed);
}

/// Returns `(ssr, planar, taa, decals)` CLI overrides currently registered.
pub fn feature_overrides() -> (Option<bool>, Option<bool>, Option<bool>, Option<bool>) {
    (
        decode_override(CLI_SSR.load(Ordering::Relaxed)),
        decode_override(CLI_PLANAR.load(Ordering::Relaxed)),
        decode_override(CLI_TAA.load(Ordering::Relaxed)),
        decode_override(CLI_DECALS.load(Ordering::Relaxed)),
    )
}

/// Applies any registered CLI overrides on top of a preset's settings.
pub fn apply_feature_overrides(settings: &mut QualitySettings) {
    if let Some(v) = decode_override(CLI_SSR.load(Ordering::Relaxed)) {
        settings.ssr_enabled = v;
    }
    if let Some(v) = decode_override(CLI_PLANAR.load(Ordering::Relaxed)) {
        settings.planar_reflections = v;
    }
    if let Some(v) = decode_override(CLI_TAA.load(Ordering::Relaxed)) {
        settings.taa_enabled = v;
    }
    if let Some(v) = decode_override(CLI_DECALS.load(Ordering::Relaxed)) {
        settings.decal_enabled = v;
    }
}

fn nearest_taps(taps: u32) -> u32 {
    if taps < 2 {
        1
    } else if taps < 7 {
        4
    } else {
        9
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_preset_is_standard() {
        assert_eq!(QualityPreset::default(), QualityPreset::Standard);
        assert_eq!(
            QualitySettings::default(),
            QualityPreset::Standard.settings()
        );
    }

    #[test]
    fn preset_table_matches_design_spec() {
        let p = QualityPreset::Performance.settings();
        assert_eq!(p.render_scale, 0.75);
        assert_eq!(
            (p.csm_cascades, p.csm_resolution, p.csm_pcf_taps),
            (2, 1024, 1)
        );
        assert!(!p.gtao_enabled);
        assert_eq!((p.gtao_directions, p.gtao_steps), (4, 2));
        assert_eq!(p.contact_shadow_steps, 0);
        assert_eq!(p.bloom_mips, 3);
        assert_eq!((p.volumetric_steps, p.volumetric_local_lights), (12, 2));
        assert_eq!(p.particle_fraction, 0.30);
        assert_eq!(p.debris_cap, 64);
        assert!(!p.fxaa && p.rcas);
        // P1 features stay off on Performance.
        assert!(!p.ssr_enabled && !p.planar_reflections && !p.decal_enabled && !p.taa_enabled);
        // v0.3.1 P3D post stack: all cinematic extras off on Performance.
        assert!(
            !p.auto_exposure
                && !p.dof_enabled
                && !p.motion_blur_enabled
                && !p.bloom_physical
                && !p.lens_dirt
        );
        assert_eq!(p.halation, 0.0);
        assert_eq!(p.chromatic_aberration, 0.0);

        let s = QualityPreset::Standard.settings();
        assert_eq!(s.render_scale, 1.0);
        assert_eq!(
            (s.csm_cascades, s.csm_resolution, s.csm_pcf_taps),
            (4, 1536, 4)
        );
        assert!(s.gtao_enabled);
        assert_eq!((s.gtao_directions, s.gtao_steps), (4, 2));
        assert_eq!(s.contact_shadow_steps, 6);
        assert_eq!(s.bloom_mips, 5);
        assert_eq!((s.volumetric_steps, s.volumetric_local_lights), (24, 4));
        assert_eq!(s.particle_fraction, 0.70);
        assert_eq!(s.debris_cap, 140);
        assert!(s.fxaa && s.rcas);
        // v0.3.1 P1: half-res SSR + planar fallback + decals land in Standard.
        assert!(s.ssr_enabled && s.ssr_half_res);
        assert_eq!((s.ssr_steps, s.ssr_max_dist), (16, 24.0));
        assert!(s.planar_reflections);
        assert_eq!(s.planar_res_scale, 0.5);
        assert!(s.decal_enabled);
        assert_eq!(s.decal_capacity, 1600);
        assert!(!s.taa_enabled);
        // v0.3.1 P3D: Standard gets auto-exposure, physical bloom and subtle CA.
        assert!(s.auto_exposure && s.bloom_physical);
        assert_eq!(s.exposure_bias, 0.0);
        assert_eq!(s.chromatic_aberration, 0.15);
        assert!(!s.dof_enabled && !s.motion_blur_enabled && !s.lens_dirt);
        assert_eq!(s.halation, 0.0);

        let u = QualityPreset::Ultra.settings();
        assert_eq!(u.render_scale, 1.0);
        assert_eq!(
            (u.csm_cascades, u.csm_resolution, u.csm_pcf_taps),
            (4, 2048, 9)
        );
        assert!(u.csm_soft_pcf);
        assert!(u.gtao_enabled && u.gtao_bilateral);
        assert_eq!((u.gtao_directions, u.gtao_steps), (6, 3));
        assert_eq!(u.contact_shadow_steps, 10);
        assert_eq!(u.bloom_mips, 5);
        assert!(u.bloom_scatter > 0.0);
        assert_eq!((u.volumetric_steps, u.volumetric_local_lights), (36, 8));
        assert_eq!(u.particle_fraction, 1.0);
        assert_eq!(u.debris_cap, 220);
        assert!(u.fxaa && u.rcas);
        // Ultra widens the SSR ray march and planar/decal budgets.
        assert!(u.ssr_enabled && u.ssr_half_res);
        assert_eq!((u.ssr_steps, u.ssr_max_dist), (24, 32.0));
        assert!(u.planar_reflections);
        assert_eq!(u.planar_res_scale, 0.75);
        assert!(u.decal_enabled);
        assert_eq!(u.decal_capacity, 3400);
        assert!(!u.taa_enabled);
        // Ultra adds DOF, motion blur, halation and lens dirt on top of Standard.
        assert!(u.auto_exposure && u.bloom_physical);
        assert_eq!(u.chromatic_aberration, 0.15);
        assert!(!u.dof_enabled && u.motion_blur_enabled);
        assert_eq!(u.motion_blur_shutter, 0.5);
        assert_eq!(u.halation, 0.35);
        assert!(u.lens_dirt);
    }

    #[test]
    fn preset_ids_and_cycles_are_stable() {
        assert_eq!(
            QualityPreset::from_id("performance"),
            Some(QualityPreset::Performance)
        );
        assert_eq!(
            QualityPreset::from_id(" PERF "),
            Some(QualityPreset::Performance)
        );
        assert_eq!(
            QualityPreset::from_id("standard"),
            Some(QualityPreset::Standard)
        );
        assert_eq!(QualityPreset::from_id("ULTRA"), Some(QualityPreset::Ultra));
        assert_eq!(QualityPreset::from_id("cinematic"), None);

        assert_eq!(QualityPreset::Performance.next(), QualityPreset::Standard);
        assert_eq!(QualityPreset::Standard.next(), QualityPreset::Ultra);
        assert_eq!(QualityPreset::Ultra.next(), QualityPreset::Performance);
        assert_eq!(QualityPreset::Performance.cycle(-1), QualityPreset::Ultra);
        assert_eq!(QualityPreset::Ultra.cycle(0), QualityPreset::Ultra);
    }

    #[test]
    fn clamping_rejects_out_of_range_values() {
        let wild = QualitySettings {
            render_scale: f32::NAN,
            csm_cascades: 99,
            csm_resolution: 16,
            csm_pcf_taps: 7,
            gtao_directions: 0,
            gtao_steps: 99,
            contact_shadow_steps: 99,
            bloom_mips: 1,
            bloom_scatter: 9.0,
            volumetric_steps: 1,
            volumetric_local_lights: 99,
            particle_fraction: -2.0,
            debris_cap: 10_000,
            ..QualityPreset::Ultra.settings()
        }
        .clamped();

        assert_eq!(wild.render_scale, 1.0);
        assert_eq!(wild.csm_cascades, 4);
        assert_eq!(wild.csm_resolution, 512);
        assert_eq!(wild.csm_pcf_taps, 9);
        assert_eq!(wild.gtao_directions, 1);
        assert_eq!(wild.gtao_steps, 4);
        assert_eq!(wild.contact_shadow_steps, 10);
        assert_eq!(wild.bloom_mips, 3);
        assert_eq!(wild.bloom_scatter, 1.0);
        assert_eq!(wild.volumetric_steps, 4);
        assert_eq!(wild.volumetric_local_lights, 8);
        assert_eq!(wild.particle_fraction, 0.0);
        assert_eq!(wild.debris_cap, 512);
    }

    #[test]
    fn low_tap_counts_map_to_supported_pcf_modes() {
        let base = QualityPreset::Standard.settings();
        assert_eq!(
            QualitySettings {
                csm_pcf_taps: 0,
                ..base
            }
            .clamped()
            .csm_pcf_taps,
            1
        );
        assert_eq!(
            QualitySettings {
                csm_pcf_taps: 5,
                ..base
            }
            .clamped()
            .csm_pcf_taps,
            4
        );
        assert_eq!(
            QualitySettings {
                csm_pcf_taps: 8,
                ..base
            }
            .clamped()
            .csm_pcf_taps,
            9
        );
    }

    #[test]
    fn hot_swap_diff_targets_the_right_subsystems() {
        let perf = QualityPreset::Performance.settings();
        let std = QualityPreset::Standard.settings();
        let ultra = QualityPreset::Ultra.settings();

        assert!(!std.change_to(&std).any());

        let to_ultra = perf.change_to(&ultra);
        assert!(
            to_ultra.shadows
                && to_ultra.post
                && to_ultra.volumetrics
                && to_ultra.weather
                && to_ultra.debris
        );

        // Standard -> Ultra only changes shadow res/PCF, GTAO, contact, scatter,
        // volumetrics, particles and debris; render scale and bloom mips stay put.
        let s2u = std.change_to(&ultra);
        assert!(s2u.shadows && s2u.post && s2u.volumetrics && s2u.weather && s2u.debris);
        assert_eq!(std.bloom_mips, ultra.bloom_mips);

        // A particle-only tweak must not force shadow/post work.
        let particles = QualitySettings {
            particle_fraction: 0.5,
            ..std
        };
        let change = std.change_to(&particles);
        assert!(change.weather);
        assert!(!change.shadows && !change.post && !change.volumetrics && !change.debris);
    }

    #[test]
    fn render_size_scales_and_rounds() {
        assert_eq!(
            QualityPreset::Standard.settings().render_size(1280, 720),
            (1280, 720)
        );
        assert_eq!(
            QualityPreset::Performance.settings().render_size(1280, 720),
            (960, 540)
        );
        assert_eq!(
            QualityPreset::Performance
                .settings()
                .render_size(1920, 1080),
            (1440, 810)
        );
        assert_eq!(
            QualityPreset::Performance.settings().render_size(1, 1),
            (1, 1)
        );
    }

    #[test]
    fn lod_bias_and_high_res_radius_follow_the_preset_ladder() {
        let perf = QualityPreset::Performance.settings();
        let std = QualityPreset::Standard.settings();
        let ultra = QualityPreset::Ultra.settings();

        assert_eq!((perf.lod_bias, perf.high_res_tex_radius), (0.70, 55.0));
        assert_eq!((std.lod_bias, std.high_res_tex_radius), (1.0, 95.0));
        assert_eq!((ultra.lod_bias, ultra.high_res_tex_radius), (1.35, 150.0));
        assert!(perf.lod_bias < std.lod_bias && std.lod_bias < ultra.lod_bias);
        assert!(
            perf.high_res_tex_radius < std.high_res_tex_radius
                && std.high_res_tex_radius < ultra.high_res_tex_radius
        );

        // A streamed-material radius change must not rebuild shadow/post targets:
        // it is read per frame by the residency system.
        let tighter = QualitySettings {
            high_res_tex_radius: 48.0,
            ..std
        };
        assert!(!std.change_to(&tighter).any());
    }

    #[test]
    fn wave2_feature_preset_ladder() {
        // Performance keeps every v0.3.1 P1 feature off; Standard enables the
        // safe set; Ultra widens the budgets. TAA stays off in every preset
        // until the perf gate is measured.
        let perf = QualityPreset::Performance.settings();
        assert!(!perf.ssr_enabled && !perf.planar_reflections && !perf.decal_enabled);
        let std = QualityPreset::Standard.settings();
        assert!(std.ssr_enabled && std.ssr_half_res && std.planar_reflections && std.decal_enabled);
        let ultra = QualityPreset::Ultra.settings();
        assert!(
            ultra.ssr_enabled
                && ultra.ssr_half_res
                && ultra.planar_reflections
                && ultra.decal_enabled
        );
        assert!(ultra.ssr_steps > std.ssr_steps);
        assert!(ultra.ssr_max_dist > std.ssr_max_dist);
        assert!(ultra.planar_res_scale > std.planar_res_scale);
        assert!(ultra.decal_capacity > std.decal_capacity);

        for preset in QualityPreset::ALL {
            let s = preset.settings();
            assert!(!s.taa_enabled, "{preset:?}");
            assert_eq!(s.taa_blend, 0.1, "{preset:?}");
        }
        // v0.3.1 P3D post-stack ladder: Performance off, Standard gets the
        // subtle cinematic base, Ultra adds DOF/motion blur/halation/lens dirt.
        assert!(!perf.auto_exposure && !perf.bloom_physical && !perf.dof_enabled);
        assert!(!perf.motion_blur_enabled && !perf.lens_dirt);
        assert_eq!(perf.halation, 0.0);
        assert_eq!(perf.chromatic_aberration, 0.0);

        assert!(std.auto_exposure && std.bloom_physical);
        assert_eq!(std.exposure_bias, 0.0);
        assert_eq!(std.chromatic_aberration, 0.15);
        assert!(!std.dof_enabled && !std.motion_blur_enabled && !std.lens_dirt);
        assert_eq!(std.halation, 0.0);
        assert_eq!(std.motion_blur_shutter, 0.5);

        assert!(ultra.auto_exposure && ultra.bloom_physical);
        assert_eq!(ultra.exposure_bias, 0.0);
        assert_eq!(ultra.chromatic_aberration, 0.15);
        assert!(!ultra.dof_enabled && ultra.motion_blur_enabled && ultra.lens_dirt);
        assert_eq!(ultra.motion_blur_shutter, 0.5);
        assert_eq!(ultra.halation, 0.35);
    }

    #[test]
    fn presets_are_sanitized_stable() {
        for preset in QualityPreset::ALL {
            let s = preset.settings();
            assert_eq!(s.clamped(), s, "{preset:?} changed under clamped()");
        }
    }

    #[test]
    fn wave0_feature_clamping_rejects_out_of_range_values() {
        let wild = QualitySettings {
            ssr_enabled: true,
            ssr_half_res: false,
            ssr_steps: 9_999,
            ssr_max_dist: f32::INFINITY,
            planar_reflections: true,
            planar_res_scale: f32::NAN,
            taa_enabled: true,
            taa_blend: 9.0,
            decal_enabled: true,
            decal_capacity: u32::MAX,
            auto_exposure: true,
            exposure_bias: f32::NEG_INFINITY,
            dof_enabled: true,
            motion_blur_enabled: true,
            motion_blur_shutter: -3.0,
            bloom_physical: true,
            halation: f32::NAN,
            lens_dirt: true,
            chromatic_aberration: 7.0,
            ..QualityPreset::Ultra.settings()
        }
        .clamped();

        assert!(wild.ssr_enabled && !wild.ssr_half_res && wild.planar_reflections);
        assert!(wild.taa_enabled && wild.decal_enabled && wild.auto_exposure);
        assert!(wild.dof_enabled && wild.motion_blur_enabled);
        assert!(wild.bloom_physical && wild.lens_dirt);
        assert_eq!(wild.ssr_steps, 64);
        assert_eq!(wild.ssr_max_dist, 24.0);
        assert_eq!(wild.planar_res_scale, 0.5);
        assert_eq!(wild.taa_blend, 1.0);
        assert_eq!(wild.decal_capacity, 4096);
        assert_eq!(wild.exposure_bias, 0.0);
        assert_eq!(wild.motion_blur_shutter, 0.0);
        assert_eq!(wild.halation, 0.0);
        assert_eq!(wild.chromatic_aberration, 1.0);

        let low = QualitySettings {
            ssr_steps: 0,
            ssr_max_dist: -5.0,
            planar_res_scale: 0.01,
            taa_blend: -1.0,
            exposure_bias: -100.0,
            halation: -1.0,
            chromatic_aberration: -1.0,
            ..QualityPreset::Performance.settings()
        }
        .clamped();
        assert_eq!(low.ssr_steps, 0);
        assert_eq!(low.ssr_max_dist, 1.0);
        assert_eq!(low.planar_res_scale, 0.25);
        assert_eq!(low.taa_blend, 0.0);
        assert_eq!(low.exposure_bias, -8.0);
        assert_eq!(low.halation, 0.0);
        assert_eq!(low.chromatic_aberration, 0.0);
    }

    #[test]
    fn wave0_feature_changes_route_to_the_right_buckets() {
        let base = QualityPreset::Standard.settings();

        // Standard enables SSR by default, so toggling it off is a feature change.
        let ssr = QualitySettings {
            ssr_enabled: !base.ssr_enabled,
            ..base
        };
        let c = base.change_to(&ssr);
        assert!(c.features && c.any());
        assert!(!c.shadows && !c.post && !c.volumetrics && !c.weather && !c.debris);

        let taa = QualitySettings {
            taa_enabled: true,
            ..base
        };
        let c = base.change_to(&taa);
        assert!(c.post);
        assert!(!c.features);

        let decal = QualitySettings {
            decal_capacity: 3400,
            ..base
        };
        assert!(base.change_to(&decal).features);

        assert!(!base.change_to(&base).any());
    }
}
