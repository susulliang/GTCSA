use std::sync::Arc;
use winit::window::Window;

/// v0.3.1 Wave 0 PBR shader include chain. Chunks are prepended in this exact
/// order after `common.wgsl` and before the PBR body. Each chunk is owned by a
/// single workstream and namespaces every function (`em_`, `gd_`, `sl_`, `dm_`,
/// `wet_`, `fol_`, `cc_`), so parallel agents can edit chunks without ever
/// touching `pbr.wgsl`.
const PBR_CHUNK_ORDER: &[(&str, &str)] = &[
    (
        "inc/emissive.wgsl",
        include_str!("../../../assets/shaders/inc/emissive.wgsl"),
    ),
    (
        "inc/ground_detail.wgsl",
        include_str!("../../../assets/shaders/inc/ground_detail.wgsl"),
    ),
    (
        "inc/surface_layers.wgsl",
        include_str!("../../../assets/shaders/inc/surface_layers.wgsl"),
    ),
    (
        "inc/detail_maps.wgsl",
        include_str!("../../../assets/shaders/inc/detail_maps.wgsl"),
    ),
    (
        "inc/wetness.wgsl",
        include_str!("../../../assets/shaders/inc/wetness.wgsl"),
    ),
    (
        "inc/foliage.wgsl",
        include_str!("../../../assets/shaders/inc/foliage.wgsl"),
    ),
    (
        "inc/clearcoat.wgsl",
        include_str!("../../../assets/shaders/inc/clearcoat.wgsl"),
    ),
    (
        "inc/interior_parallax.wgsl",
        include_str!("../../../assets/shaders/inc/interior_parallax.wgsl"),
    ),
];

/// The PBR body, kept so `load_shader_with_common` can recognise it even when
/// the caller passes a custom label (e.g. `"pbr_shader"`).
const PBR_BODY: &str = include_str!("../../../assets/shaders/pbr.wgsl");

/// Builds `common.wgsl` + every ordered PBR chunk + `wgsl_body`. Non-PBR
/// shaders never go through this path.
fn pbr_shader_source(wgsl_body: &str) -> String {
    let common = include_str!("../../../assets/shaders/common.wgsl");
    let mut full = String::with_capacity(common.len() + wgsl_body.len() + 8192);
    full.push_str(common);
    for (name, chunk) in PBR_CHUNK_ORDER {
        full.push_str("\n// ---- v0.3.1 chunk: ");
        full.push_str(name);
        full.push_str(" ----\n");
        full.push_str(chunk);
    }
    full.push('\n');
    full.push_str(wgsl_body);
    full
}

/// How the swapchain should present frames. `Mailbox`/`Immediate` trade tearing or
/// power for lower input-to-photon latency (useful for a tactical shooter).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresentModePreference {
    #[default]
    Auto,
    Fifo,
    Mailbox,
    Immediate,
}

impl PresentModePreference {
    fn to_wgpu(self) -> wgpu::PresentMode {
        match self {
            Self::Auto => wgpu::PresentMode::AutoVsync,
            Self::Fifo => wgpu::PresentMode::Fifo,
            Self::Mailbox => wgpu::PresentMode::Mailbox,
            Self::Immediate => wgpu::PresentMode::Immediate,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ContextOptions {
    pub present_mode: PresentModePreference,
    /// Frames the swapchain may queue. `None` keeps the driver default (usually 2).
    /// Lower values reduce latency but can starve the GPU.
    pub max_frame_latency: Option<u32>,
    /// Requests `TIMESTAMP_QUERY` when the adapter offers it, so `--pass-costs` can
    /// measure each pass. Off by default: gameplay never pays for the queries.
    pub gpu_timestamps: bool,
}

/// Owns the core wgpu device, queue, and (for windowed runs) the swapchain surface.
pub struct RenderContext {
    /// `None` for headless capture/testing contexts built with
    /// [`RenderContext::new_headless`]; such a context can only render through
    /// `Renderer::capture_frame_png`, never present.
    pub surface: Option<wgpu::Surface<'static>>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    pub size: (u32, u32),
    /// Window DPI factor. HUD layout divides physical pixels by this before
    /// deriving its resolution scale, so 4K at 200% is not double-scaled.
    pub dpi_scale: f32,
}

impl RenderContext {
    pub fn new(window: Arc<Window>, options: ContextOptions) -> Self {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        let dpi_scale = window.scale_factor() as f32;

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window)
            .expect("create wgpu surface");

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .expect("request wgpu adapter");
        let info = adapter.get_info();
        println!(
            "[render] adapter: {} | backend {:?} | {:?}",
            info.name, info.backend, info.device_type
        );

        // wgpu splits timestamp support in two: owning a query set, and writing
        // timestamps straight into a command encoder (what the pass boundaries use).
        let timestamp_features =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        let timestamps = options.gpu_timestamps && adapter.features().contains(timestamp_features);
        if options.gpu_timestamps {
            println!(
                "[render] pass timestamps {}",
                if timestamps {
                    "enabled"
                } else {
                    "unavailable on this adapter"
                }
            );
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("cs3_device"),
            required_features: if timestamps {
                timestamp_features
            } else {
                wgpu::Features::empty()
            },
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            default_queue: wgpu::QueueDescriptor {
                label: Some("cs3_queue"),
            },
        }))
        .expect("request wgpu device");

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !format!("{f:?}").contains("Srgb"))
            .unwrap_or(caps.formats[0]);

        let mut config = surface
            .get_default_config(&adapter, width, height)
            .expect("surface default config");
        config.format = format;
        config.present_mode = options.present_mode.to_wgpu();
        if let Some(latency) = options.max_frame_latency {
            config.desired_maximum_frame_latency = latency.clamp(1, 4);
        }
        surface.configure(&device, &config);

        Self {
            surface: Some(surface),
            device,
            queue,
            config,
            size: (width, height),
            dpi_scale,
        }
    }

    /// Builds a context without a swapchain, for offscreen capture and tests.
    ///
    /// Only `capture_frame_png` can drive this context: presenting a frame needs a
    /// real window surface. Everything else (pipelines, shadows, post targets, the
    /// HUD atlas) is identical to the windowed path.
    pub fn new_headless(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Self {
        let width = size.0.max(1);
        let height = size.1.max(1);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        };
        Self {
            surface: None,
            device,
            queue,
            config,
            size: (width, height),
            dpi_scale: 1.0,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.size = (width, height);
        self.config.width = width;
        self.config.height = height;
        if let Some(surface) = &self.surface {
            surface.configure(&self.device, &self.config);
        }
    }

    pub fn load_shader_with_common(&self, label: &str, wgsl_body: &str) -> wgpu::ShaderModule {
        // The PBR shader (and only it) receives the ordered chunk prelude.
        if label == "pbr.wgsl" || label == "pbr_shader" || wgsl_body == PBR_BODY {
            return self.load_pbr_shader(label, wgsl_body);
        }
        let common = include_str!("../../../assets/shaders/common.wgsl");
        let full = format!("{common}\n{wgsl_body}");
        self.device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(full.into()),
            })
    }

    /// Loads the PBR shader with `common.wgsl`, then every ordered chunk from
    /// [`PBR_CHUNK_ORDER`], then `wgsl_body`.
    pub fn load_pbr_shader(&self, label: &str, wgsl_body: &str) -> wgpu::ShaderModule {
        let full = pbr_shader_source(wgsl_body);
        self.device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(full.into()),
            })
    }

    pub fn load_shader_standalone(&self, label: &str, wgsl: &str) -> wgpu::ShaderModule {
        self.device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(wgsl.into()),
            })
    }
}

#[cfg(test)]
mod tests {
    use wgpu::naga::front::wgsl;
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

    fn assert_wgsl_valid(name: &str, src: &str) {
        let module = wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name} WGSL parse failed:\n{}", e.emit_to_string(src)));
        let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} WGSL validation failed: {e:?}"));
    }

    #[test]
    fn all_wgsl_shaders_parse_and_validate() {
        let common = include_str!("../../../assets/shaders/common.wgsl");
        // PBR gets common + the ordered chunk prelude; every other shader gets
        // common.wgsl only, byte-for-byte as before.
        assert_wgsl_valid(
            "pbr.wgsl",
            &super::pbr_shader_source(include_str!("../../../assets/shaders/pbr.wgsl")),
        );
        let with_common = [
            ("sky.wgsl", include_str!("../../../assets/shaders/sky.wgsl")),
            (
                "froxel_volumetrics.wgsl",
                include_str!("../../../assets/shaders/froxel_volumetrics.wgsl"),
            ),
            (
                "snow_particles.wgsl",
                include_str!("../../../assets/shaders/snow_particles.wgsl"),
            ),
            (
                "steam_plumes.wgsl",
                include_str!("../../../assets/shaders/steam_plumes.wgsl"),
            ),
            (
                "bloom.wgsl",
                include_str!("../../../assets/shaders/bloom.wgsl"),
            ),
            (
                "gtao.wgsl",
                include_str!("../../../assets/shaders/gtao.wgsl"),
            ),
            (
                "post_tonemap_fxaa.wgsl",
                include_str!("../../../assets/shaders/post_tonemap_fxaa.wgsl"),
            ),
            (
                "sun_shafts.wgsl",
                include_str!("../../../assets/shaders/sun_shafts.wgsl"),
            ),
            (
                "post_grade.wgsl",
                include_str!("../../../assets/shaders/post_grade.wgsl"),
            ),
            (
                "post_retro.wgsl",
                include_str!("../../../assets/shaders/post_retro.wgsl"),
            ),
            (
                "laser_beam.wgsl",
                include_str!("../../../assets/shaders/laser_beam.wgsl"),
            ),
        ];
        for (name, body) in with_common {
            assert_wgsl_valid(name, &format!("{common}\n{body}"));
        }
        assert_wgsl_valid(
            "shadow.wgsl",
            include_str!("../../../assets/shaders/shadow.wgsl"),
        );
        assert_wgsl_valid(
            "hud_2d.wgsl",
            include_str!("../../../assets/shaders/hud_2d.wgsl"),
        );
        // The flat editor shader is standalone: no common.wgsl prepend, so its
        // binding declaration stays limited to the three flat buffers.
        assert_wgsl_valid(
            "flat.wgsl",
            include_str!("../../../assets/shaders/flat.wgsl"),
        );
    }

    #[test]
    fn pbr_chunks_parse_and_validate_with_common() {
        let common = include_str!("../../../assets/shaders/common.wgsl");
        assert_eq!(
            super::PBR_CHUNK_ORDER
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>(),
            vec![
                "inc/emissive.wgsl",
                "inc/ground_detail.wgsl",
                "inc/surface_layers.wgsl",
                "inc/detail_maps.wgsl",
                "inc/wetness.wgsl",
                "inc/foliage.wgsl",
                "inc/clearcoat.wgsl",
                "inc/interior_parallax.wgsl",
            ],
            "PBR chunk order is part of the Wave 0 contract"
        );
        for (name, chunk) in super::PBR_CHUNK_ORDER {
            assert_wgsl_valid(name, &format!("{common}\n{chunk}"));
        }
    }
}
