use crate::context::RenderContext;
use bytemuck::{Pod, Zeroable};
use engine_core::Aabb;
use glam::Vec3;
use wgpu::util::DeviceExt;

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

    /// True for the rain regime (`Monsoon`): rain streaks, splashes, wet ground.
    pub fn is_rain(self) -> bool {
        matches!(self, Self::Monsoon)
    }

    /// True for the snow regime; particles keep their original snowflake path.
    pub fn is_snow(self) -> bool {
        matches!(self, Self::Snow)
    }
}

/// Default precipitation strength installed by [`WeatherSystem::set_mode`].
pub fn default_precipitation(mode: WeatherMode) -> f32 {
    match mode {
        WeatherMode::Clear => 0.0,
        WeatherMode::Snow => 0.45,
        WeatherMode::Monsoon => 0.85,
    }
}

/// Default horizontal wind (m/s) installed by [`WeatherSystem::set_mode`].
/// The x component is uploaded as `FrameUniforms.weather.z` and slants the
/// monsoon rain streaks; snow keeps its gentle drift.
pub fn default_wind(mode: WeatherMode) -> Vec3 {
    match mode {
        WeatherMode::Monsoon => Vec3::new(6.5, 0.0, 1.8),
        _ => Vec3::new(1.8, 0.0, 0.8),
    }
}

/// Precipitation amount [0..1] for a regime; Clear never precipitates.
pub fn precipitation_for(mode: WeatherMode, intensity: f32) -> f32 {
    match mode {
        WeatherMode::Clear => 0.0,
        WeatherMode::Snow | WeatherMode::Monsoon => intensity.clamp(0.0, 1.0),
    }
}

/// Surface wetness [0..1] for a regime. Monsoon wets the city even before the
/// downpour peaks; snow leaves a faint damp sheen so the switch is not a pop.
pub fn wetness_for(mode: WeatherMode, intensity: f32) -> f32 {
    let precip = precipitation_for(mode, intensity);
    match mode {
        WeatherMode::Clear => 0.0,
        WeatherMode::Snow => 0.14 * precip,
        WeatherMode::Monsoon => (0.35 + 0.62 * precip).clamp(0.0, 1.0),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SnowParticleGpu {
    pos: [f32; 4],
    vel: [f32; 4],
}

/// Weight of each daylight phase at `hour` (0..24). The three weights sum to 1.
///
/// Both the froxel fog look and the post grade presets partition the day through
/// this single function, so the two systems can never disagree about whether it
/// is sunset.
pub fn time_of_day_weights(hour: f32) -> (f32, f32, f32) {
    let h = if hour.is_finite() {
        hour.rem_euclid(24.0)
    } else {
        12.0
    };
    let day = smoothstep(7.5, 9.5, h) * (1.0 - smoothstep(15.6, 17.4, h));
    let dusk = smoothstep(15.6, 17.4, h) * (1.0 - smoothstep(19.0, 20.4, h));
    let night = (1.0 - day - dusk).max(0.0);
    (day, dusk, night)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < f32::EPSILON {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Participating-medium look for the froxel volumetric pass.
///
/// Everything the fog shader needs to stop being a hardcoded constant lives here
/// and is a pure function of the time of day, so the sunset shafts are a
/// consequence of the sky model instead of a separate "special effect" switch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogLook {
    /// Ground-level extinction (1/m) before the height and depth terms.
    pub density: f32,
    /// Exponential height falloff (1/m): haze pools in the street canyon.
    pub height_falloff: f32,
    /// Henyey-Greenstein anisotropy; higher means tighter forward shafts.
    pub phase_g: f32,
    /// Multiplier on in-scattered sunlight: the godray strength.
    pub sun_gain: f32,
    /// Warm, sun-facing in-scatter colour.
    pub haze: Vec3,
    /// Cool, shadow-side in-scatter colour (split-toned against `haze`).
    pub shadow_haze: Vec3,
    /// Near-field clarity in 0..1; 0 is uniform fog, 1 clears the first metres.
    pub depth_bias: f32,
}

impl FogLook {
    /// Daytime: Chongqing hazy silver-grey air with a soft forward lobe.
    pub const DAY: Self = Self {
        density: 0.0032,
        height_falloff: 0.048,
        phase_g: 0.68,
        sun_gain: 1.35,
        haze: Vec3::new(0.72, 0.75, 0.79),
        shadow_haze: Vec3::new(0.52, 0.56, 0.63),
        depth_bias: 0.28,
    };

    /// Sunset: thicker medium, a strong forward lobe and warm in-scatter so the
    /// low sun carves visible shafts between the towers. The tints stay muted on
    /// purpose: the shipped look is deliberately desaturated, so the warmth comes
    /// from hue rather than chroma.
    pub const SUNSET: Self = Self {
        density: 0.0046,
        height_falloff: 0.052,
        phase_g: 0.84,
        sun_gain: 3.4,
        haze: Vec3::new(0.84, 0.73, 0.63),
        shadow_haze: Vec3::new(0.44, 0.49, 0.59),
        depth_bias: 0.38,
    };

    /// Night / blue hour: dense cold haze, no strong sun lobe.
    pub const NIGHT: Self = Self {
        density: 0.0030,
        height_falloff: 0.080,
        phase_g: 0.60,
        sun_gain: 0.35,
        haze: Vec3::new(0.14, 0.18, 0.26),
        shadow_haze: Vec3::new(0.07, 0.10, 0.18),
        depth_bias: 0.60,
    };

    /// Monsoon downpour: denser, cooler blue-slate rain haze with the forward
    /// sun lobe mostly killed by the cloud deck. Blended in on top of the
    /// time-of-day look so a rainy sunset keeps some horizon warmth.
    pub const MONSOON: Self = Self {
        density: 0.0108,
        height_falloff: 0.062,
        phase_g: 0.52,
        sun_gain: 0.42,
        haze: Vec3::new(0.33, 0.41, 0.53),
        shadow_haze: Vec3::new(0.15, 0.20, 0.29),
        depth_bias: 0.24,
    };

    fn mix(a: Self, b: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            density: a.density + (b.density - a.density) * t,
            height_falloff: a.height_falloff + (b.height_falloff - a.height_falloff) * t,
            phase_g: a.phase_g + (b.phase_g - a.phase_g) * t,
            sun_gain: a.sun_gain + (b.sun_gain - a.sun_gain) * t,
            haze: a.haze.lerp(b.haze, t),
            shadow_haze: a.shadow_haze.lerp(b.shadow_haze, t),
            depth_bias: a.depth_bias + (b.depth_bias - a.depth_bias) * t,
        }
    }
}

/// Manages shifting daylight sky/sun colors, roof height occlusion map, GPU
/// snow/rain particles and the HK monsoon wetness state.
pub struct WeatherSystem {
    pub time_of_day: f32,
    /// Precipitation strength [0..1]: snow in `Snow` mode, rain in `Monsoon` mode.
    pub snow_intensity: f32,
    /// Share of the particle buffer that is drawn/updated (quality preset).
    pub particle_fraction: f32,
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
    /// Number of particles the quality preset allows this frame.
    pub fn active_particles(&self) -> usize {
        let frac = if self.particle_fraction.is_finite() {
            self.particle_fraction.clamp(0.0, 1.0)
        } else {
            1.0
        };
        ((SNOW_PARTICLES as f32) * frac).round() as usize
    }

    /// Current precipitation amount regardless of phase (0 when clear).
    pub fn precipitation(&self) -> f32 {
        precipitation_for(self.mode, self.snow_intensity)
    }

    /// Rain accumulation [0..1] driving wet asphalt, puddle ripples and streaks.
    /// Snow leaves a faint damp sheen so the transition is not a hard pop.
    pub fn wetness(&self) -> f32 {
        wetness_for(self.mode, self.snow_intensity)
    }

    /// Switches regime and picks a sensible default intensity for it.
    pub fn set_mode(&mut self, mode: WeatherMode) {
        self.mode = mode;
        self.snow_intensity = default_precipitation(mode);
        self.wind = default_wind(mode);
    }

    pub fn cycle_mode(&mut self) -> WeatherMode {
        let next = self.mode.next();
        self.set_mode(next);
        next
    }

    pub fn new(
        ctx: &RenderContext,
        frame_buf: &wgpu::Buffer,
        linear_sampler: &wgpu::Sampler,
    ) -> Self {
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
        let particle_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("snow_particles_ssbo"),
                contents: bytemuck::cast_slice(&init_particles),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            });

        let compute_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particle_buf.as_entire_binding(),
                },
            ],
        });

        let render_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&roof_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: particle_buf.as_entire_binding(),
                },
            ],
        });

        let shader = ctx.load_shader_with_common(
            "snow_shader",
            include_str!("../../../assets/shaders/snow_particles.wgsl"),
        );
        let compute_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("snow_compute_pl"),
                bind_group_layouts: &[Some(&compute_bgl)],
                immediate_size: 0,
            });
        let render_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("snow_render_pl"),
                bind_group_layouts: &[Some(&render_bgl)],
                immediate_size: 0,
            });

        let compute_pipeline =
            ctx.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("snow_cs"),
                    layout: Some(&compute_pl),
                    module: &shader,
                    entry_point: Some("cs_update"),
                    compilation_options: Default::default(),
                    cache: None,
                });

        let render_pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
            particle_fraction: 1.0,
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
        let (dir, sun_color, sun_int, zenith, horizon) = if (18.25..=20.5).contains(&hour) {
            let dir = Vec3::new(-0.20, 0.76, 0.62).normalize();
            let sun_color = Vec3::new(0.58, 0.78, 1.0);
            let sun_int = 1.10;
            let zenith = Vec3::new(0.015, 0.04, 0.09);
            let horizon = Vec3::new(0.05, 0.13, 0.20);
            (dir, sun_color, sun_int, zenith, horizon)
        } else {
            let angle = ((hour - 6.0) / 12.0) * std::f32::consts::PI;
            let elev = angle.sin();
            let dir = Vec3::new(angle.cos() * 0.75, elev.max(0.08), 0.48).normalize();
            let day_t = elev.clamp(0.0, 1.0);
            let sunset_t = (1.0 - (elev - 0.15).abs() * 3.5).clamp(0.0, 1.0);

            let sun_color = Vec3::new(1.0, 0.95, 0.89).lerp(Vec3::new(1.0, 0.48, 0.22), sunset_t);
            let sun_int = if elev > -0.05 {
                1.0 + day_t * 2.15
            } else {
                0.35
            };
            let zenith = Vec3::new(0.04, 0.07, 0.16).lerp(Vec3::new(0.32, 0.42, 0.56), day_t);
            let horizon = Vec3::new(0.10, 0.14, 0.24)
                .lerp(Vec3::new(0.68, 0.72, 0.76), day_t)
                .lerp(Vec3::new(0.85, 0.45, 0.28), sunset_t * 0.65);
            (dir, sun_color, sun_int, zenith, horizon)
        };
        // Rain regime: overcast cloud deck dims and cools the sun and flattens
        // the sky gradient. Clear and Snow are returned untouched.
        let (sun_color, sun_int, zenith, horizon) = apply_monsoon_daylight(
            self.mode,
            self.snow_intensity,
            sun_color,
            sun_int,
            zenith,
            horizon,
        );
        (dir, sun_color, sun_int, zenith, horizon)
    }

    /// Time-of-day fog look for the froxel pass. Blends the three presets through
    /// [`time_of_day_weights`], so 17.9 (the slice's scene hour) is pure sunset and
    /// noon is pure day without a hard switch at either boundary. In the Monsoon
    /// regime the time-of-day look is pulled toward the denser, cooler
    /// [`FogLook::MONSOON`] rain haze.
    pub fn evaluate_fog(&self) -> FogLook {
        let base = fog_look(self.time_of_day);
        match self.mode {
            WeatherMode::Monsoon => monsoon_fog_look(base, self.wetness()),
            _ => base,
        }
    }
}

/// The pure part of [`WeatherSystem::evaluate_fog`], testable without a GPU.
pub fn fog_look(hour: f32) -> FogLook {
    let (day_w, dusk_w, night_w) = time_of_day_weights(hour);
    // Day and sunset are the same daylight family, so they blend by their relative
    // share; night then takes over by its own weight. Endpoints reproduce the
    // presets exactly instead of asymptotically.
    let daylight = (day_w + dusk_w).max(1e-6);
    let day_side = FogLook::mix(FogLook::DAY, FogLook::SUNSET, dusk_w / daylight);
    FogLook::mix(day_side, FogLook::NIGHT, night_w.clamp(0.0, 1.0))
}

/// Pulls the time-of-day fog look toward the monsoon rain haze by wetness.
/// At `wet == 0` it still blends 45 % toward the rain look (a wet regime is
/// always overcast), and at `wet == 1` it is 98 % monsoon.
pub fn monsoon_fog_look(base: FogLook, wet: f32) -> FogLook {
    let t = (0.45 + 0.55 * wet.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    FogLook::mix(base, FogLook::MONSOON, t)
}

/// Rain-regime daylight response. Monsoon dims the sun (0.42x at full overcast,
/// scaled down further when the downpour is light) and cools sun/sky colours
/// toward blue-slate overcast. Clear and Snow pass through untouched.
pub fn apply_monsoon_daylight(
    mode: WeatherMode,
    intensity: f32,
    sun_color: Vec3,
    sun_int: f32,
    zenith: Vec3,
    horizon: Vec3,
) -> (Vec3, f32, Vec3, Vec3) {
    if !mode.is_rain() {
        return (sun_color, sun_int, zenith, horizon);
    }
    let overcast = (0.55 + 0.45 * intensity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let sun_color = sun_color.lerp(Vec3::new(0.72, 0.80, 0.92), 0.55 * overcast);
    let sun_int = sun_int * (0.42 * overcast);
    let zenith = zenith.lerp(Vec3::new(0.10, 0.13, 0.19), 0.60 * overcast);
    let horizon = horizon.lerp(Vec3::new(0.16, 0.24, 0.38), 0.80 * overcast);
    (sun_color, sun_int, zenith, horizon)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_weights_partition_the_day() {
        for hour in [0.0, 6.0, 9.5, 13.0, 17.9, 20.0, 23.5, 26.0, f32::NAN] {
            let (day, dusk, night) = time_of_day_weights(hour);
            assert!((day + dusk + night - 1.0).abs() < 1e-5, "hour {hour}");
            assert!(day >= 0.0 && dusk >= 0.0 && night >= 0.0, "hour {hour}");
        }
    }

    #[test]
    fn scene_hour_is_sunset() {
        let (day, dusk, night) = time_of_day_weights(17.9);
        assert!(dusk > 0.99, "17.9 must be sunset, got {dusk}");
        assert!(day < 0.01 && night < 0.01);
    }

    #[test]
    fn noon_is_day() {
        let (day, dusk, night) = time_of_day_weights(13.0);
        assert!(day > 0.99, "13:00 must be day, got {day}");
        assert!(dusk < 0.01 && night < 0.01);
    }

    #[test]
    fn sunset_fog_has_a_stronger_forward_lobe_than_day() {
        assert!(FogLook::SUNSET.phase_g > FogLook::DAY.phase_g);
        assert!(FogLook::SUNSET.sun_gain > FogLook::DAY.sun_gain * 2.0);
        assert!(FogLook::SUNSET.density > FogLook::DAY.density);
        // Warm in-scatter: red above blue at sunset, the other way round by day.
        assert!(FogLook::SUNSET.haze.x > FogLook::SUNSET.haze.z);
        assert!(FogLook::DAY.haze.z > FogLook::DAY.haze.x);
        // The cool shadow side stays cool in both presets.
        assert!(FogLook::SUNSET.shadow_haze.z > FogLook::SUNSET.shadow_haze.x);
    }

    #[test]
    fn fog_look_blends_monotonically_between_presets() {
        let dusk = FogLook::mix(FogLook::DAY, FogLook::SUNSET, 0.5);
        assert!(dusk.density > FogLook::DAY.density && dusk.density < FogLook::SUNSET.density);
        assert!(dusk.sun_gain > FogLook::DAY.sun_gain && dusk.sun_gain < FogLook::SUNSET.sun_gain);
        assert!(
            (dusk.phase_g - (FogLook::DAY.phase_g + FogLook::SUNSET.phase_g) * 0.5).abs() < 1e-6
        );
        // Endpoints reproduce the presets exactly.
        assert_eq!(
            FogLook::mix(FogLook::DAY, FogLook::SUNSET, 0.0),
            FogLook::DAY
        );
        assert_eq!(
            FogLook::mix(FogLook::DAY, FogLook::SUNSET, 1.0),
            FogLook::SUNSET
        );
    }

    #[test]
    fn fog_look_tracks_the_scene_hour() {
        let sunset = fog_look(17.9);
        let day = fog_look(13.0);
        let night = fog_look(1.0);
        assert!((sunset.density - FogLook::SUNSET.density).abs() < 1e-4);
        assert!((day.density - FogLook::DAY.density).abs() < 1e-4);
        assert!((night.density - FogLook::NIGHT.density).abs() < 1e-4);
        // Sunset is the warmest of the three.
        assert!(sunset.haze.x > day.haze.x && sunset.haze.x > night.haze.x);
    }

    #[test]
    fn clear_regime_has_no_precipitation_or_wetness() {
        assert_eq!(default_precipitation(WeatherMode::Clear), 0.0);
        assert_eq!(precipitation_for(WeatherMode::Clear, 1.0), 0.0);
        assert_eq!(wetness_for(WeatherMode::Clear, 1.0), 0.0);
        assert!(!WeatherMode::Clear.is_rain());
        assert!(!WeatherMode::Clear.is_snow());
        assert_eq!(WeatherMode::Clear.code(), 0.0);
    }

    #[test]
    fn monsoon_selects_rain_streaks_wind_and_wet_ground() {
        let mode = WeatherMode::Monsoon;
        assert!(mode.is_rain());
        assert!(!mode.is_snow());
        assert_eq!(mode.code(), 2.0, "shader mode 2 = rain streaks");
        let intensity = default_precipitation(mode);
        assert!(intensity > 0.5, "downpour intensity, got {intensity}");
        assert_eq!(precipitation_for(mode, intensity), intensity);
        let wet = wetness_for(mode, intensity);
        assert!(wet > 0.8, "monsoon must wet the ground, got {wet}");
        // Even a light monsoon drizzle keeps a wet street.
        assert!(wetness_for(mode, 0.0) >= 0.35);
        let wind = default_wind(mode);
        assert!(wind.x > 3.0, "strong lateral gust slants the streaks");
        assert_eq!(wind.y, 0.0);
    }

    #[test]
    fn snow_regime_is_unchanged() {
        let mode = WeatherMode::Snow;
        assert!(mode.is_snow());
        assert!(!mode.is_rain());
        assert_eq!(mode.code(), 1.0, "shader mode 1 = snowflakes");
        assert_eq!(default_precipitation(mode), 0.45);
        assert_eq!(default_wind(mode), Vec3::new(1.8, 0.0, 0.8));
        assert_eq!(precipitation_for(mode, 0.45), 0.45);
        assert!((wetness_for(mode, 0.45) - 0.14 * 0.45).abs() < 1e-6);
        // Snow intensity is clamped exactly like before.
        assert_eq!(precipitation_for(mode, 2.0), 1.0);
        assert_eq!(precipitation_for(mode, -1.0), 0.0);
    }

    #[test]
    fn monsoon_fog_is_denser_cooler_and_dimmer_than_sunset() {
        let m = FogLook::MONSOON;
        let s = FogLook::SUNSET;
        assert!(m.density > s.density * 2.0, "rain haze must be much denser");
        assert!(
            m.sun_gain < s.sun_gain * 0.25,
            "cloud deck kills the sun lobe"
        );
        // Blue-slate in-scatter: blue above red, unlike the warm sunset haze.
        assert!(m.haze.z > m.haze.x && m.haze.z > m.haze.y);
        assert!(m.shadow_haze.z > m.shadow_haze.x);
        assert!(m.haze.x < s.haze.x, "cooler than sunset");
    }

    #[test]
    fn monsoon_fog_blends_on_top_of_the_time_of_day_look() {
        let sunset = fog_look(17.9);
        let wet = monsoon_fog_look(sunset, 1.0);
        assert!(wet.density > sunset.density);
        // The rain haze shifts blue-slate: the blue/red balance rises sharply.
        assert!(wet.haze.z / wet.haze.x > sunset.haze.z / sunset.haze.x * 1.5);
        assert!(wet.haze.x < sunset.haze.x);
        assert!(wet.density <= FogLook::MONSOON.density);
        // At zero wetness the regime still pulls toward overcast, but less.
        let dry = monsoon_fog_look(sunset, 0.0);
        assert!(dry.density > sunset.density && dry.density < wet.density);
    }

    #[test]
    fn monsoon_daylight_dims_the_sun_and_leaves_other_regimes_untouched() {
        let sun = Vec3::new(1.0, 0.48, 0.22);
        let zen = Vec3::new(0.32, 0.42, 0.56);
        let hor = Vec3::new(0.85, 0.45, 0.28);
        let clear = apply_monsoon_daylight(WeatherMode::Clear, 0.85, sun, 2.0, zen, hor);
        assert_eq!(clear, (sun, 2.0, zen, hor));
        let snow = apply_monsoon_daylight(WeatherMode::Snow, 0.45, sun, 2.0, zen, hor);
        assert_eq!(snow, (sun, 2.0, zen, hor));
        let rain = apply_monsoon_daylight(WeatherMode::Monsoon, 0.85, sun, 2.0, zen, hor);
        assert!(rain.1 < 1.0, "sun must be dimmed, got {}", rain.1);
        assert!(rain.2.z > rain.2.x, "sky shifts blue-slate");
        assert!(rain.3.z > rain.3.x, "horizon shifts blue-slate");
    }
}
