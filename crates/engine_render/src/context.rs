use std::sync::Arc;
use winit::window::Window;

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
}

/// Owns the core wgpu device, queue, and window surface.
pub struct RenderContext {
    pub surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    pub size: (u32, u32),
}

impl RenderContext {
    pub fn new(window: Arc<Window>, options: ContextOptions) -> Self {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window).expect("create wgpu surface");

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

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("cs3_device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            default_queue: wgpu::QueueDescriptor { label: Some("cs3_queue") },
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
            surface,
            device,
            queue,
            config,
            size: (width, height),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.size = (width, height);
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    pub fn load_shader_with_common(&self, label: &str, wgsl_body: &str) -> wgpu::ShaderModule {
        let common = include_str!("../../../assets/shaders/common.wgsl");
        let full = format!("{common}\n{wgsl_body}");
        self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(full.into()),
        })
    }

    pub fn load_shader_standalone(&self, label: &str, wgsl: &str) -> wgpu::ShaderModule {
        self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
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
        let module = wgsl::parse_str(src).unwrap_or_else(|e| panic!("{name} WGSL parse failed:\n{}", e.emit_to_string(src)));
        let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
        validator.validate(&module).unwrap_or_else(|e| panic!("{name} WGSL validation failed: {e:?}"));
    }

    #[test]
    fn all_wgsl_shaders_parse_and_validate() {
        let common = include_str!("../../../assets/shaders/common.wgsl");
        let with_common = [
            ("pbr.wgsl", include_str!("../../../assets/shaders/pbr.wgsl")),
            ("sky.wgsl", include_str!("../../../assets/shaders/sky.wgsl")),
            ("froxel_volumetrics.wgsl", include_str!("../../../assets/shaders/froxel_volumetrics.wgsl")),
            ("snow_particles.wgsl", include_str!("../../../assets/shaders/snow_particles.wgsl")),
            ("steam_plumes.wgsl", include_str!("../../../assets/shaders/steam_plumes.wgsl")),
            ("bloom.wgsl", include_str!("../../../assets/shaders/bloom.wgsl")),
            ("gtao.wgsl", include_str!("../../../assets/shaders/gtao.wgsl")),
            ("post_tonemap_fxaa.wgsl", include_str!("../../../assets/shaders/post_tonemap_fxaa.wgsl")),
            ("post_grade.wgsl", include_str!("../../../assets/shaders/post_grade.wgsl")),
            ("laser_beam.wgsl", include_str!("../../../assets/shaders/laser_beam.wgsl")),
        ];
        for (name, body) in with_common {
            assert_wgsl_valid(name, &format!("{common}\n{body}"));
        }
        assert_wgsl_valid("shadow.wgsl", include_str!("../../../assets/shaders/shadow.wgsl"));
        assert_wgsl_valid("hud_2d.wgsl", include_str!("../../../assets/shaders/hud_2d.wgsl"));
    }
}
