use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use wgpu::util::DeviceExt;
use engine_core::Aabb;
use crate::context::RenderContext;

pub const SNOW_PARTICLES: usize = 6144;
pub const ROOF_MAP_RES: u32 = 128;

/// Precipitation regime. The particle system, sky haze and surface shading all read
/// this, so one switch turns the alpine snowstorm into an HK monsoon downpour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherMode {
    Clear,
    Snow,
    Monsoon,
}

impl WeatherMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "CLEAR",
            Self::Snow => "SNOW",
            Self::Monsoon => "MONSOON",
        }
    }

    /// Value uploaded to `FrameUniforms.weather.x` (0 clear / 1 snow / 2 rain).
    pub fn code(self) -> f32 {
        match self {
            Self::Clear => 0.0,
            Self::Snow => 1.0,
            Self::Monsoon => 2.0,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Clear => Self::Snow,
            Self::Snow => Self::Monsoon,
            Self::Monsoon => Self::Clear,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SnowParticleGpu {
    pos: [f32; 4],
    vel: [f32; 4],
}

/// Manages shifting daylight sky/sun colors, roof height occlusion map, GPU
/// snow/rain particles and the HK monsoon wetness state.
pub struct WeatherSystem {
    pub time_of_day: f32,
    /// Precipitation strength [0..1]: snow in `Snow` mode, rain in `Monsoon` mode.
    pub snow_intensity: f32,
    pub mode: WeatherMode,
    /// Horizontal monsoon wind velocity in m/s (also slants the rain streaks).
    pub wind: Vec3,
    pub roof_tex: wgpu::Texture,
    pub roof_view: wgpu::TextureView,
    pub particle_buf: wgpu::Buffer,
    pub compute_pipeline: wgpu::ComputePipeline,
    pub render_pipeline: wgpu::RenderPipeline,
    pub compute_bg: wgpu::BindGroup,
    pub render_bg: wgpu::BindGroup,
}

impl WeatherSystem {
    /// Current precipitation amount regardless of phase (0 when clear).
    pub fn precipitation(&self) -> f32 {
        match self.mode {
            WeatherMode::Clear => 0.0,
            WeatherMode::Snow | WeatherMode::Monsoon => self.snow_intensity.clamp(0.0, 1.0),
        }
    }

    /// Rain accumulation [0..1] driving wet asphalt, puddle ripples and streaks.
    /// Snow leaves a faint damp sheen so the transition is not a hard pop.
    pub fn wetness(&self) -> f32 {
        match self.mode {
            WeatherMode::Clear => 0.0,
            WeatherMode::Snow => 0.14 * self.precipitation(),
            WeatherMode::Monsoon => (0.35 + 0.62 * self.precipitation()).clamp(0.0, 1.0),
        }
    }

    /// Switches regime and picks a sensible default intensity for it.
    pub fn set_mode(&mut self, mode: WeatherMode) {
        self.mode = mode;
        self.snow_intensity = match mode {
            WeatherMode::Clear => 0.0,
            WeatherMode::Snow => 0.45,
            WeatherMode::Monsoon => 0.85,
        };
        self.wind = match mode {
            WeatherMode::Monsoon => Vec3::new(6.5, 0.0, 1.8),
            _ => Vec3::new(1.8, 0.0, 0.8),
        };
    }

    pub fn cycle_mode(&mut self) -> WeatherMode {
        let next = self.mode.next();
        self.set_mode(next);
        next
    }

    pub fn new(ctx: &RenderContext, frame_buf: &wgpu::Buffer, linear_sampler: &wgpu::Sampler) -> Self {
        let roof_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roof_height_map"),
            size: wgpu::Extent3d {
                width: ROOF_MAP_RES,
                height: ROOF_MAP_RES,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let roof_view = roof_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let mut init_particles = Vec::with_capacity(SNOW_PARTICLES);
        for i in 0..SNOW_PARTICLES {
            let fi = i as f32;
            let x = ((fi * 17.31).sin() * 0.5) * 48.0;
            let z = ((fi * 43.17).cos() * 0.5) * 48.0;
            let y = (fi % 20.0) * 1.1;
            init_particles.push(SnowParticleGpu {
                pos: [x, y, z, 0.035 + (i % 5) as f32 * 0.008],
                vel: [0.0, -3.5, 0.0, fi * 0.713],
            });
        }
        let particle_buf = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow_particles_ssbo"),
            contents: bytemuck::cast_slice(&init_particles),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let compute_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("snow_compute_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let compute_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("snow_compute_bg"),
            layout: &compute_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particle_buf.as_entire_binding() },
            ],
        });

        let render_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("snow_render_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let render_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("snow_render_bg"),
            layout: &render_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&roof_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(linear_sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: particle_buf.as_entire_binding() },
            ],
        });

        let shader = ctx.load_shader_with_common(
            "snow_shader",
            include_str!("../../../assets/shaders/snow_particles.wgsl"),
        );
        let compute_pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("snow_compute_pl"),
            bind_group_layouts: &[Some(&compute_bgl)],
            immediate_size: 0,
        });
        let render_pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("snow_render_pl"),
            bind_group_layouts: &[Some(&render_bgl)],
            immediate_size: 0,
        });

        let compute_pipeline = ctx.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("snow_cs"),
            layout: Some(&compute_pl),
            module: &shader,
            entry_point: Some("cs_update"),
            compilation_options: Default::default(),
            cache: None,
        });

        let render_pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("snow_render"),
            layout: Some(&render_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            time_of_day: 13.5, // crisp alpine afternoon by default
            snow_intensity: 0.75,
            mode: WeatherMode::Snow,
            wind: Vec3::new(1.8, 0.0, 0.8),
            roof_tex,
            roof_view,
            particle_buf,
            compute_pipeline,
            render_pipeline,
            compute_bg,
            render_bg,
        }
    }

    /// Rebuilds the top-down roof occlusion map whenever map/destructible roofs change.
    pub fn update_roof_map(&self, queue: &wgpu::Queue, roofs: &[Aabb]) {
        let mut pixels = vec![0u16; (ROOF_MAP_RES * ROOF_MAP_RES * 4) as usize];
        for z in 0..ROOF_MAP_RES {
            for x in 0..ROOF_MAP_RES {
                let wx = (x as f32 / ROOF_MAP_RES as f32) * 128.0 - 64.0;
                let wz = (z as f32 / ROOF_MAP_RES as f32) * 128.0 - 64.0;
                let mut roof_y = -20.0f32;
                for r in roofs {
                    if wx >= r.min.x && wx <= r.max.x && wz >= r.min.z && wz <= r.max.z {
                        roof_y = roof_y.max(r.min.y);
                    }
                }
                let h = f32_to_f16_bits(roof_y);
                let i = ((z * ROOF_MAP_RES + x) * 4) as usize;
                pixels[i] = h;
                pixels[i + 1] = 0;
                pixels[i + 2] = 0;
                pixels[i + 3] = f32_to_f16_bits(1.0);
            }
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.roof_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&pixels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROOF_MAP_RES * 8),
                rows_per_image: Some(ROOF_MAP_RES),
            },
            wgpu::Extent3d {
                width: ROOF_MAP_RES,
                height: ROOF_MAP_RES,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Returns (sun_dir, sun_color, sun_intensity, sky_zenith, sky_horizon).
    pub fn evaluate_daylight(&self) -> (Vec3, Vec3, f32, Vec3, Vec3) {
        let hour = self.time_of_day.rem_euclid(24.0);
        // Deep cyberpunk blue-hour twilight between 18:15 and 20:30
        if (18.25..=20.5).contains(&hour) {
            let dir = Vec3::new(-0.20, 0.76, 0.62).normalize();
            let sun_color = Vec3::new(0.58, 0.78, 1.0);
            let sun_int = 1.10;
            let zenith = Vec3::new(0.015, 0.04, 0.09);
            let horizon = Vec3::new(0.05, 0.13, 0.20);
            return (dir, sun_color, sun_int, zenith, horizon);
        }

        let angle = ((hour - 6.0) / 12.0) * std::f32::consts::PI;
        let elev = angle.sin();
        let dir = Vec3::new(angle.cos() * 0.75, elev.max(0.08), 0.48).normalize();
        let day_t = elev.clamp(0.0, 1.0);
        let sunset_t = (1.0 - (elev - 0.15).abs() * 3.5).clamp(0.0, 1.0);

        let sun_color = Vec3::new(1.0, 0.94, 0.88).lerp(Vec3::new(1.0, 0.48, 0.22), sunset_t);
        let sun_int = if elev > -0.05 { 1.0 + day_t * 3.5 } else { 0.35 };
        let zenith = Vec3::new(0.04, 0.07, 0.16).lerp(Vec3::new(0.18, 0.38, 0.72), day_t);
        let horizon = Vec3::new(0.10, 0.14, 0.24)
            .lerp(Vec3::new(0.64, 0.74, 0.86), day_t)
            .lerp(Vec3::new(0.85, 0.45, 0.28), sunset_t * 0.65);

        (dir, sun_color, sun_int, zenith, horizon)
    }
}

fn f32_to_f16_bits(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let mant = (bits >> 13) & 0x03FF;
    if exp <= 0 {
        sign
    } else if exp >= 31 {
        sign | 0x7C00
    } else {
        sign | ((exp as u16) << 10) | (mant as u16)
    }
}
