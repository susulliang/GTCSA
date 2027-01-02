use crate::context::RenderContext;
use crate::quality::QualitySettings;
use crate::weather::{FogLook, time_of_day_weights};
use glam::Vec3;

/// Anamorphic streak buffer is sourced from bloom mip 2 (1/8 res) and blurred horizontally.
const STREAK_MIP: usize = 2;

/// The one saturation value every preset keeps. v0.2.8 shipped a deliberate
/// desaturation hotfix (1.03 -> 0.90); v0.2.21 raises the pinned value to 0.94
/// for the punchier Watch-Dogs-style grade. Presets may change contrast and
/// split toning, never this pinned field.
pub const GRADE_SATURATION: f32 = 0.94;

/// Time-of-day colour grade preset. Contrast and split toning change with the
/// preset; saturation is pinned to [`GRADE_SATURATION`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradeLook {
    /// Luma mix; always [`GRADE_SATURATION`] by design.
    pub saturation: f32,
    /// Contrast around the 0.5 pivot (>1 adds punch, <1 flattens).
    pub contrast: f32,
    /// Split-tone strength: 0 is neutral, 1 fully tints shadows and highlights.
    pub split: f32,
    /// Black lift applied after the contrast curve.
    pub toe: f32,
    /// Tint for the shadow end of the ramp.
    pub shadow_tint: Vec3,
    /// Tint for the highlight end of the ramp.
    pub highlight_tint: Vec3,
    /// Weight of the Dual-Kawase bloom in the composite.
    pub bloom_gain: f32,
    /// Gain on the analytic sun disk; 0 disables it (night).
    pub sun_gain: f32,
}

impl GradeLook {
    pub const DAY: Self = Self {
        saturation: GRADE_SATURATION,
        contrast: 1.08,
        split: 0.36,
        toe: 0.006,
        shadow_tint: Vec3::new(0.945, 0.995, 1.03),
        highlight_tint: Vec3::new(1.035, 1.00, 0.95),
        bloom_gain: 0.92,
        sun_gain: 0.85,
    };

    pub const SUNSET: Self = Self {
        saturation: GRADE_SATURATION,
        // Calibrated for the default 17.8 h sunset: richer S-curve contrast,
        // a stronger warm-highlight / cool-shadow split and a slightly deeper
        // toe, with bloom pulled back so hot emissives roll off instead of
        // smearing across the frame.
        contrast: 1.22,
        split: 0.52,
        toe: 0.010,
        shadow_tint: Vec3::new(0.93, 0.98, 1.08),
        highlight_tint: Vec3::new(1.09, 1.01, 0.92),
        bloom_gain: 1.08,
        sun_gain: 1.0,
    };

    pub const NIGHT: Self = Self {
        saturation: GRADE_SATURATION,
        contrast: 1.14,
        split: 0.38,
        toe: 0.014,
        shadow_tint: Vec3::new(0.90, 0.97, 1.12),
        highlight_tint: Vec3::new(1.05, 1.00, 1.02),
        bloom_gain: 1.05,
        sun_gain: 0.0,
    };

    fn mix(a: Self, b: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            saturation: GRADE_SATURATION,
            contrast: a.contrast + (b.contrast - a.contrast) * t,
            split: a.split + (b.split - a.split) * t,
            toe: a.toe + (b.toe - a.toe) * t,
            shadow_tint: a.shadow_tint.lerp(b.shadow_tint, t),
            highlight_tint: a.highlight_tint.lerp(b.highlight_tint, t),
            bloom_gain: a.bloom_gain + (b.bloom_gain - a.bloom_gain) * t,
            sun_gain: a.sun_gain + (b.sun_gain - a.sun_gain) * t,
        }
    }
}

/// Grade preset for a scene hour, blended through the same weights the fog uses.
pub fn grade_look(hour: f32) -> GradeLook {
    let (day_w, dusk_w, night_w) = time_of_day_weights(hour);
    let daylight = (day_w + dusk_w).max(1e-6);
    let day_side = GradeLook::mix(GradeLook::DAY, GradeLook::SUNSET, dusk_w / daylight);
    GradeLook::mix(day_side, GradeLook::NIGHT, night_w.clamp(0.0, 1.0))
}

/// Human-readable preset name for logs and the capture manifest.
pub fn grade_preset_label(hour: f32) -> &'static str {
    let (day_w, dusk_w, night_w) = time_of_day_weights(hour);
    if dusk_w >= day_w && dusk_w >= night_w {
        "sunset"
    } else if day_w >= night_w {
        "day"
    } else {
        "night"
    }
}

/// Compacts a [`GradeLook`] into the three `vec4`s the grade shader reads.
pub fn grade_uniforms(look: &GradeLook) -> ([f32; 4], [f32; 4], [f32; 4]) {
    (
        [look.saturation, look.contrast, look.split, look.toe],
        [
            look.shadow_tint.x,
            look.shadow_tint.y,
            look.shadow_tint.z,
            look.bloom_gain,
        ],
        [
            look.highlight_tint.x,
            look.highlight_tint.y,
            look.highlight_tint.z,
            look.sun_gain,
        ],
    )
}

/// Compacts a [`FogLook`] into the three `vec4`s the volumetric shader reads.
/// `march_distance` is quality-scaled by the caller, never hardcoded in WGSL.
pub fn fog_uniforms(look: &FogLook, march_distance: f32) -> ([f32; 4], [f32; 4], [f32; 4]) {
    (
        [
            look.density,
            look.height_falloff,
            look.phase_g,
            look.sun_gain,
        ],
        [look.haze.x, look.haze.y, look.haze.z, march_distance],
        [
            look.shadow_haze.x,
            look.shadow_haze.y,
            look.shadow_haze.z,
            look.depth_bias,
        ],
    )
}

/// Hard bounds for the eye-adaptation exposure so a locked or degenerate value can
/// never drive the composite to black or pure white.
pub const MIN_EXPOSURE: f32 = 0.05;
pub const MAX_EXPOSURE: f32 = 8.0;

/// HDR color/depth targets, Dual-Kawase Bloom + anamorphic streak,
/// Half-Res GTAO + Contact Shadows, then a two-stage output chain:
/// `composite` (HDR -> tonemapped display-referred LDR) and
/// `grade` (FXAA + RCAS + colour grade + grain + vignette -> swapchain).
///
/// Splitting the old single mega-shader means tonemapping runs once per pixel instead
/// of once per FXAA/RCAS tap (the old path re-sampled HDR, AO, bloom and volumetrics
/// up to 13 times per pixel).
///
/// All scene-referred targets follow `render_size`, which the quality preset can
/// scale below the swapchain size. The grade pass samples them with a filtered
/// sampler, so the same code path performs the bilinear/RCAS upscale.
pub struct PostSystem {
    pub hdr_tex: wgpu::Texture,
    pub hdr_view: wgpu::TextureView,
    pub depth_tex: wgpu::Texture,
    pub depth_view: wgpu::TextureView,
    pub ldr_tex: wgpu::Texture,
    pub ldr_view: wgpu::TextureView,
    pub streak_tex: wgpu::Texture,
    pub streak_view: wgpu::TextureView,
    /// Quarter-res screen-space sun shafts (godrays between the towers).
    pub shaft_tex: wgpu::Texture,
    pub shaft_view: wgpu::TextureView,
    pub shaft_bgl: wgpu::BindGroupLayout,
    pub shaft_pipeline: wgpu::RenderPipeline,
    pub shaft_bg: Option<wgpu::BindGroup>,

    pub bloom_mips: Vec<(wgpu::Texture, wgpu::TextureView)>,
    pub bloom_bgl: wgpu::BindGroupLayout,
    pub bloom_karis_pipeline: wgpu::RenderPipeline,
    pub bloom_down_pipeline: wgpu::RenderPipeline,
    pub bloom_up_pipeline: wgpu::RenderPipeline,
    pub streak_pipeline: wgpu::RenderPipeline,
    pub bloom_down_bgs: Vec<wgpu::BindGroup>,
    pub bloom_up_bgs: Vec<wgpu::BindGroup>,
    pub streak_bg: Option<wgpu::BindGroup>,

    pub ao_raw_tex: wgpu::Texture,
    pub ao_raw_view: wgpu::TextureView,
    pub ao_blur_tex: wgpu::Texture,
    pub ao_blur_view: wgpu::TextureView,
    pub ao_bgl: wgpu::BindGroupLayout,
    pub ao_pipeline: wgpu::RenderPipeline,
    pub ao_blur_pipeline: wgpu::RenderPipeline,
    pub ao_raw_bg: Option<wgpu::BindGroup>,
    pub ao_blur_bg: Option<wgpu::BindGroup>,
    /// 1x1 white placeholder bound when GTAO is disabled.
    pub white_tex: wgpu::Texture,
    pub white_view: wgpu::TextureView,

    pub composite_pipeline: wgpu::RenderPipeline,
    pub composite_bgl: wgpu::BindGroupLayout,
    pub composite_bg: Option<wgpu::BindGroup>,
    pub grade_pipeline: wgpu::RenderPipeline,
    pub grade_bgl: wgpu::BindGroupLayout,
    pub grade_bg: Option<wgpu::BindGroup>,

    pub current_exposure: f32,
    pub exposure_initialized: bool,
    /// Fixed eye exposure for before/after comparisons and capture runs.
    /// `None` (the default) keeps the adaptive iris.
    pub exposure_lock: Option<f32>,
    pub fxaa_enabled: bool,
    pub gtao_enabled: bool,
    pub grade_enabled: bool,
    pub grain_strength: f32,
    pub streak_strength: f32,
    /// Internal scene resolution (may be below the swapchain size).
    pub render_size: (u32, u32),
    /// 90s arcade pixel path: when true the FXAA/RCAS grade is replaced by a
    /// point-sampled 480x270 pass, a 256-colour Bayer dither and a
    /// nearest-neighbour upscale. Default off.
    pub retro_enabled: bool,
    pub retro_tex: wgpu::Texture,
    pub retro_view: wgpu::TextureView,
    pub retro_bgl: wgpu::BindGroupLayout,
    pub retro_down_pipeline: wgpu::RenderPipeline,
    pub retro_up_pipeline: wgpu::RenderPipeline,
    pub retro_down_bg: Option<wgpu::BindGroup>,
    pub retro_up_bg: Option<wgpu::BindGroup>,
    pub retro_sampler: wgpu::Sampler,
    pub retro_size: (u32, u32),
    /// v0.3.1 I2: full-screen additive reflection composite (SSR + planar) and
    /// the TAA resolve blit; both write the HDR scene view in place.
    pub reflection_pipeline: wgpu::RenderPipeline,
    pub reflection_bgl: wgpu::BindGroupLayout,
    pub blit_pipeline: wgpu::RenderPipeline,
    pub blit_bgl: wgpu::BindGroupLayout,
    pub refl_sampler: wgpu::Sampler,
    /// 1x1 transparent placeholder bound when SSR or planar is inactive.
    pub clear_tex: wgpu::Texture,
    pub clear_view: wgpu::TextureView,
    device: wgpu::Device,
}

impl PostSystem {
    pub fn new(
        ctx: &RenderContext,
        frame_buf: &wgpu::Buffer,
        vol_view: &wgpu::TextureView,
        linear_sampler: &wgpu::Sampler,
        render_size: (u32, u32),
        quality: &QualitySettings,
    ) -> Self {
        let (rw, rh) = render_size;
        let bloom_mip_count = quality.bloom_mips.clamp(3, 5) as usize;
        let (hdr_tex, hdr_view, depth_tex, depth_view) = create_targets(&ctx.device, rw, rh);
        let bloom_mips = create_bloom_mips(&ctx.device, rw, rh, bloom_mip_count);
        let (ao_raw_tex, ao_raw_view, ao_blur_tex, ao_blur_view) =
            create_ao_targets(&ctx.device, rw, rh);
        let (ldr_tex, ldr_view) = create_ldr_target(&ctx.device, rw, rh);
        let (streak_tex, streak_view) = create_streak_target(&ctx.device, rw, rh);
        let (shaft_tex, shaft_view) = create_shaft_target(&ctx.device, rw, rh);
        let (white_tex, white_view) = create_white_target(&ctx.device, &ctx.queue);

        // Dual-Kawase Bloom pipelines
        let bloom_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("bloom_bgl"),
                entries: &[
                    tex2d_entry(0),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    uniform_entry(2),
                ],
            });
        let bloom_shader = ctx
            .load_shader_with_common("bloom", include_str!("../../../assets/shaders/bloom.wgsl"));
        let bloom_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("bloom_pl"),
                bind_group_layouts: &[Some(&bloom_bgl)],
                immediate_size: 0,
            });
        let bloom_karis_pipeline = make_fs_pipeline(
            &ctx.device,
            "bloom_karis",
            &bloom_pl,
            &bloom_shader,
            "fs_downsample_karis",
            wgpu::TextureFormat::Rgba16Float,
            None,
        );
        let bloom_down_pipeline = make_fs_pipeline(
            &ctx.device,
            "bloom_down",
            &bloom_pl,
            &bloom_shader,
            "fs_downsample",
            wgpu::TextureFormat::Rgba16Float,
            None,
        );
        let bloom_up_pipeline = make_fs_pipeline(
            &ctx.device,
            "bloom_up",
            &bloom_pl,
            &bloom_shader,
            "fs_upsample",
            wgpu::TextureFormat::Rgba16Float,
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            }),
        );
        let streak_pipeline = make_fs_pipeline(
            &ctx.device,
            "bloom_streak",
            &bloom_pl,
            &bloom_shader,
            "fs_streak",
            wgpu::TextureFormat::Rgba16Float,
            None,
        );

        // Sun shafts: a quarter-res depth-march toward the sun's screen position.
        let shaft_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("sun_shaft_bgl"),
                entries: &[uniform_entry(0), depth_entry(1)],
            });
        let shaft_shader = ctx.load_shader_with_common(
            "sun_shafts",
            include_str!("../../../assets/shaders/sun_shafts.wgsl"),
        );
        let shaft_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("sun_shaft_pl"),
                bind_group_layouts: &[Some(&shaft_bgl)],
                immediate_size: 0,
            });
        let shaft_pipeline = make_fs_pipeline(
            &ctx.device,
            "sun_shafts",
            &shaft_pl,
            &shaft_shader,
            "fs_main",
            wgpu::TextureFormat::Rgba16Float,
            None,
        );

        // Half-Res GTAO + Contact Shadows + Bilateral Blur pipelines
        let ao_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ao_bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    depth_entry(1),
                    tex2d_entry(2),
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let ao_shader =
            ctx.load_shader_with_common("gtao", include_str!("../../../assets/shaders/gtao.wgsl"));
        let ao_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ao_pl"),
                bind_group_layouts: &[Some(&ao_bgl)],
                immediate_size: 0,
            });
        let ao_pipeline = make_fs_pipeline(
            &ctx.device,
            "gtao_contact",
            &ao_pl,
            &ao_shader,
            "fs_gtao_contact",
            wgpu::TextureFormat::Rgba8Unorm,
            None,
        );
        let ao_blur_pipeline = make_fs_pipeline(
            &ctx.device,
            "gtao_blur",
            &ao_pl,
            &ao_shader,
            "fs_ao_blur",
            wgpu::TextureFormat::Rgba8Unorm,
            None,
        );

        // Composite (HDR scene + volumetrics + bloom + streak + AO -> display-referred LDR)
        let composite_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("post_composite_bgl"),
                entries: &[
                    uniform_entry(0),
                    tex2d_entry(1), // hdr scene
                    tex2d_entry(2), // volumetrics
                    tex2d_entry(3), // bloom
                    tex2d_entry(4), // ao
                    depth_entry(5),
                    sampler_entry(6),
                    tex2d_entry(7), // anamorphic streak
                    tex2d_entry(8), // quarter-res sun shafts
                ],
            });

        // Grade (LDR -> swapchain): FXAA, RCAS, split-tone, grain, vignette, dither.
        let grade_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("post_grade_bgl"),
                entries: &[uniform_entry(0), tex2d_entry(1), sampler_entry(2)],
            });

        let composite_shader = ctx.load_shader_with_common(
            "post_composite",
            include_str!("../../../assets/shaders/post_tonemap_fxaa.wgsl"),
        );
        let grade_shader = ctx.load_shader_with_common(
            "post_grade",
            include_str!("../../../assets/shaders/post_grade.wgsl"),
        );
        let composite_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post_composite_pl"),
                bind_group_layouts: &[Some(&composite_bgl)],
                immediate_size: 0,
            });
        let composite_pipeline = make_fs_pipeline(
            &ctx.device,
            "post_composite",
            &composite_pl,
            &composite_shader,
            "fs_composite",
            wgpu::TextureFormat::Rgba8Unorm,
            None,
        );

        let grade_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post_grade_pl"),
                bind_group_layouts: &[Some(&grade_bgl)],
                immediate_size: 0,
            });
        let grade_pipeline = make_fs_pipeline(
            &ctx.device,
            "post_grade",
            &grade_pl,
            &grade_shader,
            "fs_grade",
            ctx.config.format,
            None,
        );

        // 90s arcade path (RETRO): 480x270 point-sampled buffer, Bayer dither,
        // 256 colours, nearest-neighbour upscale. Kept beside the grade chain so
        // toggling never recreates a pipeline.
        let retro_size = RETRO_RESOLUTION;
        let (retro_tex, retro_view) = create_retro_target(&ctx.device, retro_size);
        let retro_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("post_retro_bgl"),
                entries: &[tex2d_entry(0), nearest_sampler_entry(1)],
            });
        let retro_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post_retro_pl"),
                bind_group_layouts: &[Some(&retro_bgl)],
                immediate_size: 0,
            });
        let retro_shader = ctx.load_shader_with_common(
            "post_retro",
            include_str!("../../../assets/shaders/post_retro.wgsl"),
        );
        let retro_down_pipeline = make_fs_pipeline(
            &ctx.device,
            "post_retro_down",
            &retro_pl,
            &retro_shader,
            "fs_down",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            None,
        );
        let retro_up_pipeline = make_fs_pipeline(
            &ctx.device,
            "post_retro_up",
            &retro_pl,
            &retro_shader,
            "fs_up",
            ctx.config.format,
            None,
        );
        let retro_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post_retro_point"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        // v0.3.1 I2: reflection composite + TAA blit pipelines (full-screen
        // triangles over the HDR scene target; no uniforms).
        let refl_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post_refl_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let reflection_bgl =
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("post_reflection_bgl"),
                    entries: &[sampler_entry(0), tex2d_entry(1), tex2d_entry(2)],
                });
        let reflection_shader =
            ctx.load_shader_with_common("post_reflection", REFLECTION_COMPOSITE_WGSL);
        let reflection_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post_reflection_pl"),
                bind_group_layouts: &[Some(&reflection_bgl)],
                immediate_size: 0,
            });
        let reflection_pipeline = make_fs_pipeline(
            &ctx.device,
            "post_reflection_composite",
            &reflection_pl,
            &reflection_shader,
            "fs_main",
            wgpu::TextureFormat::Rgba16Float,
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            }),
        );
        let blit_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("post_blit_bgl"),
                entries: &[sampler_entry(0), tex2d_entry(1)],
            });
        let blit_shader = ctx.load_shader_with_common("post_blit", TAA_BLIT_WGSL);
        let blit_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post_blit_pl"),
                bind_group_layouts: &[Some(&blit_bgl)],
                immediate_size: 0,
            });
        let blit_pipeline = make_fs_pipeline(
            &ctx.device,
            "post_taa_blit",
            &blit_pl,
            &blit_shader,
            "fs_main",
            wgpu::TextureFormat::Rgba16Float,
            None,
        );
        let (clear_tex, clear_view) = create_clear_target(&ctx.device, &ctx.queue);
        let mut post = Self {
            hdr_tex,
            hdr_view,
            depth_tex,
            depth_view,
            ldr_tex,
            ldr_view,
            streak_tex,
            streak_view,
            bloom_mips,
            bloom_bgl,
            bloom_karis_pipeline,
            bloom_down_pipeline,
            bloom_up_pipeline,
            streak_pipeline,
            bloom_down_bgs: Vec::new(),
            bloom_up_bgs: Vec::new(),
            streak_bg: None,
            ao_raw_tex,
            ao_raw_view,
            ao_blur_tex,
            ao_blur_view,
            ao_bgl,
            ao_pipeline,
            ao_blur_pipeline,
            ao_raw_bg: None,
            ao_blur_bg: None,
            shaft_tex,
            shaft_view,
            shaft_bgl,
            shaft_pipeline,
            shaft_bg: None,
            white_tex,
            white_view,
            composite_pipeline,
            composite_bgl,
            composite_bg: None,
            grade_pipeline,
            grade_bgl,
            grade_bg: None,
            current_exposure: 1.0,
            exposure_initialized: false,
            exposure_lock: None,
            fxaa_enabled: quality.fxaa,
            gtao_enabled: quality.gtao_enabled,
            grade_enabled: true,
            grain_strength: 0.012,
            streak_strength: 0.12,
            render_size: (rw.max(1), rh.max(1)),
            retro_enabled: false,
            retro_tex,
            retro_view,
            retro_bgl,
            retro_down_pipeline,
            retro_up_pipeline,
            retro_down_bg: None,
            retro_up_bg: None,
            retro_sampler,
            retro_size,
            reflection_pipeline,
            reflection_bgl,
            blit_pipeline,
            blit_bgl,
            refl_sampler,
            clear_tex,
            clear_view,
            device: ctx.device.clone(),
        };
        post.rebuild_bind_group(&ctx.device, frame_buf, vol_view, linear_sampler);
        post.rebuild_retro_bind_group(&ctx.device);
        post
    }

    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        w: u32,
        h: u32,
        frame_buf: &wgpu::Buffer,
        vol_view: &wgpu::TextureView,
        linear_sampler: &wgpu::Sampler,
    ) {
        let bloom_mip_count = self.bloom_mips.len().clamp(3, 5);
        let (ht, hv, dt, dv) = create_targets(device, w, h);
        self.hdr_tex = ht;
        self.hdr_view = hv;
        self.depth_tex = dt;
        self.depth_view = dv;
        self.bloom_mips = create_bloom_mips(device, w, h, bloom_mip_count);
        let (rt, rv, bt, bv) = create_ao_targets(device, w, h);
        self.ao_raw_tex = rt;
        self.ao_raw_view = rv;
        self.ao_blur_tex = bt;
        self.ao_blur_view = bv;
        let (lt, lv) = create_ldr_target(device, w, h);
        self.ldr_tex = lt;
        self.ldr_view = lv;
        let (st, sv) = create_streak_target(device, w, h);
        self.streak_tex = st;
        self.streak_view = sv;
        let (sht, shv) = create_shaft_target(device, w, h);
        self.shaft_tex = sht;
        self.shaft_view = shv;
        self.render_size = (w.max(1), h.max(1));
        self.rebuild_bind_group(device, frame_buf, vol_view, linear_sampler);
        self.rebuild_retro_bind_group(device);
    }

    /// Applies a quality preset in place. Only the targets that change shape or
    /// chain length are recreated; the pipelines and layouts are preset-agnostic
    /// because the shaders read the quality knobs from `FrameUniforms`.
    pub fn apply_quality(
        &mut self,
        device: &wgpu::Device,
        render_size: (u32, u32),
        frame_buf: &wgpu::Buffer,
        vol_view: &wgpu::TextureView,
        linear_sampler: &wgpu::Sampler,
        quality: &QualitySettings,
    ) {
        let (w, h) = (render_size.0.max(1), render_size.1.max(1));
        let mip_count = quality.bloom_mips.clamp(3, 5) as usize;
        let size_changed = self.render_size != (w, h);
        let mips_changed = self.bloom_mips.len() != mip_count;
        self.fxaa_enabled = quality.fxaa;
        self.gtao_enabled = quality.gtao_enabled;
        if size_changed {
            let (ht, hv, dt, dv) = create_targets(device, w, h);
            self.hdr_tex = ht;
            self.hdr_view = hv;
            self.depth_tex = dt;
            self.depth_view = dv;
            let (rt, rv, bt, bv) = create_ao_targets(device, w, h);
            self.ao_raw_tex = rt;
            self.ao_raw_view = rv;
            self.ao_blur_tex = bt;
            self.ao_blur_view = bv;
            let (lt, lv) = create_ldr_target(device, w, h);
            self.ldr_tex = lt;
            self.ldr_view = lv;
            let (st, sv) = create_streak_target(device, w, h);
            self.streak_tex = st;
            self.streak_view = sv;
            let (sht, shv) = create_shaft_target(device, w, h);
            self.shaft_tex = sht;
            self.shaft_view = shv;
            self.render_size = (w, h);
        }
        if size_changed || mips_changed {
            self.bloom_mips = create_bloom_mips(device, w, h, mip_count);
        }
        self.rebuild_bind_group(device, frame_buf, vol_view, linear_sampler);
        if size_changed {
            self.rebuild_retro_bind_group(device);
        }
    }

    pub fn rebuild_bind_group(
        &mut self,
        device: &wgpu::Device,
        frame_buf: &wgpu::Buffer,
        vol_view: &wgpu::TextureView,
        linear_sampler: &wgpu::Sampler,
    ) {
        let mip_count = self.bloom_mips.len().max(1);
        self.bloom_down_bgs.clear();
        self.bloom_down_bgs.push(make_bloom_bg(
            device,
            &self.bloom_bgl,
            &self.hdr_view,
            linear_sampler,
            frame_buf,
        ));
        for i in 0..(mip_count - 1) {
            self.bloom_down_bgs.push(make_bloom_bg(
                device,
                &self.bloom_bgl,
                &self.bloom_mips[i].1,
                linear_sampler,
                frame_buf,
            ));
        }
        self.bloom_up_bgs.clear();
        for i in 1..mip_count {
            self.bloom_up_bgs.push(make_bloom_bg(
                device,
                &self.bloom_bgl,
                &self.bloom_mips[i].1,
                linear_sampler,
                frame_buf,
            ));
        }
        self.streak_bg = Some(make_bloom_bg(
            device,
            &self.bloom_bgl,
            &self.bloom_mips[STREAK_MIP.min(mip_count - 1)].1,
            linear_sampler,
            frame_buf,
        ));
        self.shaft_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sun_shaft_bg"),
            layout: &self.shaft_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.depth_view),
                },
            ],
        }));

        self.ao_raw_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ao_raw_bg"),
            layout: &self.ao_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.ao_blur_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(linear_sampler),
                },
            ],
        }));
        self.ao_blur_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ao_blur_bg"),
            layout: &self.ao_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.ao_raw_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(linear_sampler),
                },
            ],
        }));

        self.composite_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_composite_bg"),
            layout: &self.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(vol_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.bloom_mips[0].1),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(if self.gtao_enabled {
                        &self.ao_blur_view
                    } else {
                        &self.white_view
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&self.streak_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&self.shaft_view),
                },
            ],
        }));
        self.grade_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_grade_bg"),
            layout: &self.grade_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.ldr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(linear_sampler),
                },
            ],
        }));
    }

    /// Quarter-res screen-space sun shafts. Runs while the scene depth buffer is
    /// still intact (before the viewmodel pass clears it) and after the froxel
    /// volumetrics, so the composite can add both in one place.
    pub fn render_sun_shafts(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(bg) = &self.shaft_bg {
            run_fs_pass(
                encoder,
                "sun_shafts",
                &self.shaft_view,
                &self.shaft_pipeline,
                bg,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
        }
    }

    /// Runs Half-Res GTAO + Contact Shadows, Bilateral Blur, Dual-Kawase HDR Bloom
    /// and the anamorphic streak generated from the resolved bloom chain.
    pub fn render_pre_passes(&self, encoder: &mut wgpu::CommandEncoder) {
        if self.gtao_enabled {
            if let (Some(raw_bg), Some(blur_bg)) = (&self.ao_raw_bg, &self.ao_blur_bg) {
                run_fs_pass(
                    encoder,
                    "gtao_contact_pass",
                    &self.ao_raw_view,
                    &self.ao_pipeline,
                    raw_bg,
                    wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                );
                run_fs_pass(
                    encoder,
                    "gtao_blur_pass",
                    &self.ao_blur_view,
                    &self.ao_blur_pipeline,
                    blur_bg,
                    wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                );
            }
        }
        let mip_count = self.bloom_mips.len();
        // Bloom Downsample (mip 0 uses Karis + soft threshold)
        if let Some(bg) = self.bloom_down_bgs.first() {
            run_fs_pass(
                encoder,
                "bloom_karis",
                &self.bloom_mips[0].1,
                &self.bloom_karis_pipeline,
                bg,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
        }
        for i in 1..mip_count {
            if let Some(bg) = self.bloom_down_bgs.get(i) {
                run_fs_pass(
                    encoder,
                    "bloom_down",
                    &self.bloom_mips[i].1,
                    &self.bloom_down_pipeline,
                    bg,
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                );
            }
        }
        // Bloom Upsample (additive tent filter from the smallest mip -> mip 0)
        for i in (0..mip_count.saturating_sub(1)).rev() {
            if let Some(bg) = self.bloom_up_bgs.get(i) {
                run_fs_pass(
                    encoder,
                    "bloom_up",
                    &self.bloom_mips[i].1,
                    &self.bloom_up_pipeline,
                    bg,
                    wgpu::LoadOp::Load,
                );
            }
        }
        // Horizontal neon streak (anamorphic lens flare look, ~1/8 res)
        if self.streak_strength > 0.001 {
            if let Some(bg) = &self.streak_bg {
                run_fs_pass(
                    encoder,
                    "bloom_streak",
                    &self.streak_view,
                    &self.streak_pipeline,
                    bg,
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                );
            }
        }
    }

    /// HDR scene -> tonemapped, gamma-encoded LDR buffer.
    pub fn render_composite(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(bg) = &self.composite_bg {
            run_fs_pass(
                encoder,
                "post_composite",
                &self.ldr_view,
                &self.composite_pipeline,
                bg,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
        }
    }

    /// v0.3.1 I2: composites SSR and planar reflections additively into the
    /// HDR scene target: `hdr.rgb += ssr.rgb + planar.rgb * (1 - ssr.a)`.
    ///
    /// `ssr_view`/`planar_view` are the premultiplied reflection targets from
    /// `SsrPass::encode` / `PlanarPass::encode`; `None` binds a transparent 1x1
    /// placeholder (SSR miss weight 1 when SSR is off, planar contributes 0 when
    /// it is off). Call after both passes have encoded and before bloom/TAA.
    pub fn render_reflection_composite(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        hdr_view: &wgpu::TextureView,
        ssr_view: Option<&wgpu::TextureView>,
        planar_view: Option<&wgpu::TextureView>,
    ) {
        let ssr = ssr_view.unwrap_or(&self.clear_view);
        let planar = planar_view.unwrap_or(&self.clear_view);
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_reflection_bg"),
            layout: &self.reflection_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(&self.refl_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(ssr),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(planar),
                },
            ],
        });
        run_fs_pass(
            encoder,
            "post_reflection_composite",
            hdr_view,
            &self.reflection_pipeline,
            &bg,
            wgpu::LoadOp::Load,
        );
    }

    /// v0.3.1 I2: full-screen copy of the TAA-resolved history target back into
    /// the HDR scene view so every downstream pass (bloom, GTAO, composite,
    /// grade) consumes the resolved image.
    pub fn render_taa_blit(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        src_view: &wgpu::TextureView,
        hdr_view: &wgpu::TextureView,
    ) {
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_taa_blit_bg"),
            layout: &self.blit_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(&self.refl_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src_view),
                },
            ],
        });
        run_fs_pass(
            encoder,
            "post_taa_blit",
            hdr_view,
            &self.blit_pipeline,
            &bg,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
    }

    /// Enables or disables the 90s arcade pixel path for the next frame.
    ///
    /// The 3D scene keeps its full textures/PBR either way: only the display
    /// chain changes (no FXAA/RCAS, point-sampled 480x270, 256 colours, nearest
    /// upscale). Safe to call every frame.
    pub fn set_retro(&mut self, enabled: bool) {
        self.retro_enabled = enabled;
    }

    pub fn retro_enabled(&self) -> bool {
        self.retro_enabled
    }

    fn rebuild_retro_bind_group(&mut self, device: &wgpu::Device) {
        self.retro_down_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_retro_down_bg"),
            layout: &self.retro_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.ldr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.retro_sampler),
                },
            ],
        }));
        self.retro_up_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_retro_up_bg"),
            layout: &self.retro_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.retro_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.retro_sampler),
                },
            ],
        }));
    }

    /// LDR scene -> 480x270 dithered 256-colour buffer -> nearest upscale onto
    /// `target`. Replaces the grade pass while retro mode is on.
    pub fn render_retro(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let Some(down) = &self.retro_down_bg else {
            return;
        };
        run_fs_pass(
            encoder,
            "post_retro_down",
            &self.retro_view,
            &self.retro_down_pipeline,
            down,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        if let Some(up) = &self.retro_up_bg {
            run_fs_pass(
                encoder,
                "post_retro_up",
                target,
                &self.retro_up_pipeline,
                up,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
        }
    }

    /// Opens a pass over an already-rendered target (retro path) so the HUD can
    /// be appended at full resolution without covering the pixel-art frame.
    pub fn begin_overlay_pass<'a>(
        &'a self,
        encoder: &'a mut wgpu::CommandEncoder,
        target: &'a wgpu::TextureView,
    ) -> wgpu::RenderPass<'a> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("post_overlay_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    /// Opens the grade pass; the caller may append the 2D HUD to the returned pass.
    pub fn begin_grade_pass<'a>(
        &'a self,
        encoder: &'a mut wgpu::CommandEncoder,
        target: &'a wgpu::TextureView,
    ) -> wgpu::RenderPass<'a> {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("post_grade_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rpass.set_pipeline(&self.grade_pipeline);
        if let Some(bg) = &self.grade_bg {
            rpass.set_bind_group(0, bg, &[]);
        }
        rpass.draw(0..3, 0..1);
        rpass
    }

    /// Smoothly adapts eye exposure between bright snowy outdoors and dim interiors.
    /// Dark adaptation is slightly faster than light adaptation, like a real iris.
    /// The first call snaps instead of ramping: a cold start used to fade in from
    /// exposure 1.0 for ~1.5s, which also made headless screenshots nondeterministic.
    ///
    /// An exposure lock (see [`Self::exposure_lock`]) pins the value instead: a
    /// dry/rain or sign/doorway comparison must not change exposure between frames.
    pub fn update_exposure(&mut self, indoor_factor: f32, sun_int: f32, dt: f32) {
        if let Some(locked) = self.exposure_lock {
            self.current_exposure = clamp_exposure(locked);
            self.exposure_initialized = true;
            return;
        }
        let target = exposure_target(indoor_factor, sun_int);
        if !self.exposure_initialized {
            self.current_exposure = target;
            self.exposure_initialized = true;
            return;
        }
        self.current_exposure = adapt_exposure(self.current_exposure, target, dt);
    }

    /// Pins the eye exposure for comparable captures, or `None` to resume the iris.
    pub fn set_exposure_lock(&mut self, exposure: Option<f32>) {
        self.exposure_lock = exposure.map(|e| e.clamp(MIN_EXPOSURE, MAX_EXPOSURE));
        if let Some(locked) = self.exposure_lock {
            self.current_exposure = locked;
            self.exposure_initialized = true;
        }
    }
}

/// Outdoor/indoor target exposure for the adaptive iris.
pub fn exposure_target(indoor_factor: f32, sun_int: f32) -> f32 {
    let outdoor_target = (1.15 / (0.6 + sun_int * 0.22)).clamp(0.45, 1.35);
    let indoor_target = 1.65;
    let indoor = indoor_factor.clamp(0.0, 1.0);
    outdoor_target * (1.0 - indoor) + indoor_target * indoor
}

/// One adaptation step toward `target`. Dark adaptation is faster than light
/// adaptation, and a negative or NaN frame time can never move exposure backwards.
pub fn adapt_exposure(current: f32, target: f32, dt: f32) -> f32 {
    let rate = if target < current { 3.4 } else { 2.1 };
    let k = (dt.max(0.0) * rate).min(1.0);
    current + (target - current) * k
}

/// Clamps an exposure value (locked or adapted) into the supported display range.
pub fn clamp_exposure(exposure: f32) -> f32 {
    if exposure.is_finite() {
        exposure.clamp(MIN_EXPOSURE, MAX_EXPOSURE)
    } else {
        1.0
    }
}

fn run_fs_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bg: &wgpu::BindGroup,
    load: wgpu::LoadOp<wgpu::Color>,
) {
    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    rpass.set_pipeline(pipeline);
    rpass.set_bind_group(0, bg, &[]);
    rpass.draw(0..3, 0..1);
}

fn make_fs_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn make_bloom_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    src_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    frame_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bloom_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(src_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: frame_buf.as_entire_binding(),
            },
        ],
    })
}

fn tex2d_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Sampler layout slot for the retro chain. The bound sampler is `Nearest`, but
/// the layout stays `Filtering` so a single layout serves both passes.
fn nearest_sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

/// Fixed 480x270 low-resolution target of the retro path (16:9).
pub const RETRO_RESOLUTION: (u32, u32) = (480, 270);

fn create_retro_target(
    device: &wgpu::Device,
    size: (u32, u32),
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("post_retro_target"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn depth_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn create_bloom_mips(
    device: &wgpu::Device,
    w: u32,
    h: u32,
    mip_count: usize,
) -> Vec<(wgpu::Texture, wgpu::TextureView)> {
    (0..mip_count)
        .map(|i| {
            let mw = (w >> (i + 1)).max(1);
            let mh = (h >> (i + 1)).max(1);
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bloom_mip"),
                size: wgpu::Extent3d {
                    width: mw,
                    height: mh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        })
        .collect()
}

fn create_ao_targets(
    device: &wgpu::Device,
    w: u32,
    h: u32,
) -> (
    wgpu::Texture,
    wgpu::TextureView,
    wgpu::Texture,
    wgpu::TextureView,
) {
    let size = wgpu::Extent3d {
        width: (w / 2).max(1),
        height: (h / 2).max(1),
        depth_or_array_layers: 1,
    };
    let make = |label: &'static str| {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        (tex, view)
    };
    let (rt, rv) = make("ao_raw");
    let (bt, bv) = make("ao_blur");
    (rt, rv, bt, bv)
}

fn create_ldr_target(device: &wgpu::Device, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("post_ldr"),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

/// Full-screen additive reflection composite: `ssr.rgb + planar.rgb * (1 - ssr.a)`.
/// Both inputs are premultiplied by their coverage mask; RGB is added straight
/// into the HDR scene (the pass uses `One + One` colour blending).
const REFLECTION_COMPOSITE_WGSL: &str = r#"
struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var s_linear: sampler;
@group(0) @binding(1) var t_ssr: texture_2d<f32>;
@group(0) @binding(2) var t_planar: texture_2d<f32>;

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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let ssr = textureSampleLevel(t_ssr, s_linear, in.uv, 0.0);
    let planar = textureSampleLevel(t_planar, s_linear, in.uv, 0.0);
    let miss = 1.0 - clamp(ssr.a, 0.0, 1.0);
    let rgb = ssr.rgb + planar.rgb * miss;
    return vec4<f32>(max(rgb, vec3<f32>(0.0)), 0.0);
}
"#;

/// Full-screen HDR copy used to write the TAA-resolved history back into the
/// scene target (`post.hdr_view`).
const TAA_BLIT_WGSL: &str = r#"
struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var s_linear: sampler;
@group(0) @binding(1) var t_src: texture_2d<f32>;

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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSampleLevel(t_src, s_linear, in.uv, 0.0).rgb, 1.0);
}
"#;

fn create_clear_target(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("post_clear_1x1"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    // Rgba16Float zero = four u16 zeros.
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &[0u8; 8],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(8),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_white_target(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("post_white"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &[255u8, 255, 255, 255],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_streak_target(
    device: &wgpu::Device,
    w: u32,
    h: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("post_streak"),
        size: wgpu::Extent3d {
            width: (w / 8).max(1),
            height: (h / 8).max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

/// Quarter-res sun-shaft target. The pass is a soft, low-frequency glow, so a
/// quarter of the frame's pixels is enough and keeps the 16 taps cheap.
fn create_shaft_target(
    device: &wgpu::Device,
    w: u32,
    h: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("post_sun_shafts"),
        size: wgpu::Extent3d {
            width: (w / 4).max(1),
            height: (h / 4).max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_targets(
    device: &wgpu::Device,
    w: u32,
    h: u32,
) -> (
    wgpu::Texture,
    wgpu::TextureView,
    wgpu::Texture,
    wgpu::TextureView,
) {
    let size = wgpu::Extent3d {
        width: w.max(1),
        height: h.max(1),
        depth_or_array_layers: 1,
    };
    let hdr_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("hdr_color"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let hdr_view = hdr_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene_depth"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

    (hdr_tex, hdr_view, depth_tex, depth_view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_lock_is_exact_and_bounded() {
        assert_eq!(clamp_exposure(0.7), 0.7);
        assert_eq!(clamp_exposure(0.0), MIN_EXPOSURE);
        assert_eq!(clamp_exposure(1.0e9), MAX_EXPOSURE);
        assert_eq!(clamp_exposure(f32::NAN), 1.0);
    }

    #[test]
    fn adaptation_converges_and_rejects_bad_dt() {
        // Dark adaptation is faster than light adaptation.
        let dark = adapt_exposure(1.0, 0.5, 0.1);
        let light = adapt_exposure(0.5, 1.0, 0.1);
        assert!(dark < 1.0 && light > 0.5);
        assert!((1.0 - dark) > (light - 0.5));

        // A huge step lands exactly on the target; a negative/NaN dt never moves.
        assert_eq!(adapt_exposure(1.0, 2.0, 1.0e6), 2.0);
        assert_eq!(adapt_exposure(1.0, 2.0, -0.5), 1.0);
        assert_eq!(adapt_exposure(1.0, 2.0, f32::NAN), 1.0);
    }

    #[test]
    fn exposure_target_moves_from_outdoor_to_indoor() {
        let outdoor = exposure_target(0.0, 1.0);
        let indoor = exposure_target(1.0, 1.0);
        assert!((0.45..=1.35).contains(&outdoor));
        assert_eq!(indoor, 1.65);
        assert!(exposure_target(0.5, 1.0) > outdoor);
    }

    #[test]
    fn every_grade_preset_keeps_the_shipped_desaturation() {
        // The pinned saturation must survive the preset table: a new preset may
        // change contrast and split toning but never drift from the shared value
        // (v0.2.8 hotfix 1.03 -> 0.90, raised to 0.94 in v0.2.21 for the WDL look).
        for look in [GradeLook::DAY, GradeLook::SUNSET, GradeLook::NIGHT] {
            assert_eq!(look.saturation, GRADE_SATURATION);
        }
        assert!((GRADE_SATURATION - 0.94).abs() < 1e-6);
        for hour in [0.0, 7.0, 13.0, 17.9, 21.0] {
            assert_eq!(grade_look(hour).saturation, GRADE_SATURATION);
        }
    }

    #[test]
    fn grade_presets_differ_in_contrast_and_split_toning() {
        let day = grade_look(13.0);
        let sunset = grade_look(17.9);
        assert!((day.contrast - GradeLook::DAY.contrast).abs() < 1e-4);
        assert!((sunset.contrast - GradeLook::SUNSET.contrast).abs() < 1e-4);
        assert!(sunset.contrast > day.contrast);
        assert!(sunset.split > day.split);
        // Sunset pushes warm highlights and cool shadows; day stays near neutral.
        assert!(sunset.highlight_tint.x > sunset.highlight_tint.z);
        assert!(sunset.shadow_tint.z > sunset.shadow_tint.x);
        assert!(
            day.shadow_tint.z - day.shadow_tint.x < sunset.shadow_tint.z - sunset.shadow_tint.x
        );
        // Bloom leans slightly harder into the sunset sun; night drops the disk.
        assert!(sunset.bloom_gain > day.bloom_gain);
        assert_eq!(grade_look(1.0).sun_gain, 0.0);
    }

    #[test]
    fn sunset_look_is_calibrated_for_the_default_hour() {
        // 17.8 h is the locked default look; it must resolve to the SUNSET preset.
        let look = grade_look(17.8);
        assert_eq!(grade_preset_label(17.8), "sunset");
        assert!((look.contrast - GradeLook::SUNSET.contrast).abs() < 1e-4);
        assert!((look.split - GradeLook::SUNSET.split).abs() < 1e-4);
        assert!((look.toe - GradeLook::SUNSET.toe).abs() < 1e-4);
        assert!((look.bloom_gain - GradeLook::SUNSET.bloom_gain).abs() < 1e-4);
        assert!((look.highlight_tint - GradeLook::SUNSET.highlight_tint).length() < 1e-4);
        assert!((look.shadow_tint - GradeLook::SUNSET.shadow_tint).length() < 1e-4);

        // Rich sunset contrast: punchier than both day and night, with a wider
        // warm-highlight / cool-shadow separation than the day preset.
        assert!(GradeLook::SUNSET.contrast > GradeLook::DAY.contrast);
        assert!(GradeLook::SUNSET.contrast > GradeLook::NIGHT.contrast);
        assert!(GradeLook::SUNSET.split > GradeLook::NIGHT.split);
        let sunset_warmth = GradeLook::SUNSET.highlight_tint.x - GradeLook::SUNSET.highlight_tint.z;
        let day_warmth = GradeLook::DAY.highlight_tint.x - GradeLook::DAY.highlight_tint.z;
        assert!(sunset_warmth > day_warmth);
        assert!(GradeLook::SUNSET.toe > GradeLook::DAY.toe);

        // Bloom is pulled back from the old 1.15 blowout but still above day.
        assert!(GradeLook::SUNSET.bloom_gain > GradeLook::DAY.bloom_gain);
        assert!(GradeLook::SUNSET.bloom_gain < 1.15);
    }

    #[test]
    fn grade_presets_stay_finite_and_in_shader_range() {
        for look in [GradeLook::DAY, GradeLook::SUNSET, GradeLook::NIGHT] {
            assert_eq!(look.saturation, GRADE_SATURATION);
            for v in [
                look.saturation,
                look.contrast,
                look.split,
                look.toe,
                look.bloom_gain,
                look.sun_gain,
                look.shadow_tint.x,
                look.shadow_tint.y,
                look.shadow_tint.z,
                look.highlight_tint.x,
                look.highlight_tint.y,
                look.highlight_tint.z,
            ] {
                assert!(v.is_finite());
            }
            // Ranges the grade shader clamps to.
            assert!((0.0..=0.1).contains(&look.toe));
            assert!((0.0..=1.0).contains(&look.split));
            assert!(look.contrast >= 1.0 && look.contrast <= 1.5);
            assert!(look.bloom_gain >= 0.0 && look.bloom_gain <= 2.0);
            assert!(look.sun_gain >= 0.0 && look.sun_gain <= 1.0);
            assert!(look.shadow_tint.min_element() > 0.5);
            assert!(look.highlight_tint.min_element() > 0.5);
        }
        // Every hour (including degenerate inputs) blends to finite uniforms.
        for hour in [
            -3.0,
            0.0,
            6.5,
            13.0,
            17.8,
            19.4,
            23.9,
            f32::NAN,
            f32::INFINITY,
        ] {
            let look = grade_look(hour);
            let (params, shadows, highlights) = grade_uniforms(&look);
            for v in params.iter().chain(shadows.iter()).chain(highlights.iter()) {
                assert!(v.is_finite(), "hour {hour} produced non-finite uniform");
            }
            assert_eq!(look.saturation, GRADE_SATURATION);
        }
    }

    #[test]
    fn grade_labels_follow_the_scene_hour() {
        assert_eq!(grade_preset_label(17.9), "sunset");
        assert_eq!(grade_preset_label(13.0), "day");
        assert_eq!(grade_preset_label(1.0), "night");
    }

    #[test]
    fn grade_uniforms_round_trip_the_look() {
        let (params, shadows, highlights) = grade_uniforms(&GradeLook::SUNSET);
        assert_eq!(params[0], GRADE_SATURATION);
        assert_eq!(params[1], GradeLook::SUNSET.contrast);
        assert_eq!(params[2], GradeLook::SUNSET.split);
        assert_eq!(shadows[3], GradeLook::SUNSET.bloom_gain);
        assert_eq!(highlights[3], GradeLook::SUNSET.sun_gain);
        assert_eq!(highlights[0], GradeLook::SUNSET.highlight_tint.x);
    }

    #[test]
    fn fog_uniforms_carry_the_quality_scaled_march() {
        let look = crate::weather::FogLook::SUNSET;
        let (params, color, shadow) = fog_uniforms(&look, 180.0);
        assert_eq!(params[0], look.density);
        assert_eq!(params[1], look.height_falloff);
        assert_eq!(params[2], look.phase_g);
        assert_eq!(params[3], look.sun_gain);
        assert_eq!(color[3], 180.0);
        assert_eq!(shadow[3], look.depth_bias);
    }
}
