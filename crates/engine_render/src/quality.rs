//! Data-driven render quality presets.
//!
//! The preset table is the single source of truth for every quality knob in the
//! renderer. `QualitySettings` is plain data: it can be validated, compared and
//! unit-tested without a GPU. `Renderer::apply_quality` consumes it and rebuilds
//! only the GPU resources that actually changed, so switching presets never
//! restarts the process.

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
                || self.rcas != next.rcas,
            volumetrics: self.volumetric_steps != next.volumetric_steps
                || self.volumetric_local_lights != next.volumetric_local_lights,
            weather: self.particle_fraction != next.particle_fraction,
            debris: self.debris_cap != next.debris_cap,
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
}

impl QualityChange {
    pub fn any(self) -> bool {
        self.shadows || self.post || self.volumetrics || self.weather || self.debris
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
}
