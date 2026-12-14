use std::path::Path;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use engine_core::Aabb;

use crate::context::RenderContext;
use crate::fx::FrameFx;
use crate::gi::{DynamicGiSystem, LocalLightGpu, PROBE_CELL_SIZE, PROBE_DIMS, PROBE_GRID_MIN};
use crate::hud::Hud2d;
use crate::material::PbrMaterial;
use crate::mesh::{GpuMesh, Vertex};
use crate::post::PostSystem;
use crate::shadow::{CSM_COUNT, ShadowCascadeSystem, ShadowDrawUniform};
use crate::volumetrics::{SMOKE_WORLD_SIZE, VolumetricSystem};
use crate::weather::{SNOW_PARTICLES, WeatherSystem};

pub const MAX_DRAWS: usize = 4096;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub view: [[f32; 4]; 4],
    pub cam_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub sky_zenith: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub flash_params: [f32; 4],
    pub post_params: [f32; 4],
    pub cascade_splits: [f32; 4],
    pub cascade_mats: [[[f32; 4]; 4]; 4],
    pub probe_grid_min: [f32; 4],
    pub probe_grid_dims: [u32; 4],
    pub smoke_bounds_min: [f32; 4],
    pub smoke_bounds_size: [f32; 4],
    pub player_shadow_a: [f32; 4],
    pub player_shadow_b: [f32; 4],
    pub player_foot_l: [f32; 4],
    pub player_foot_r: [f32; 4],
    pub laser_a: [f32; 4],
    pub laser_b: [f32; 4],
    pub spot_pos: [f32; 4],
    pub spot_dir: [f32; 4],
    pub spot_color: [f32; 4],
    pub weather: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ModelUniform {
    pub model: [[f32; 4]; 4],
    pub tint_snow: [f32; 4],
}

pub struct DrawCmd {
    pub mesh_id: usize,
    pub material_id: usize,
    pub model: Mat4,
    pub tint: Vec3,
    pub snow_weight: f32,
    pub cast_shadow: bool,
}

pub struct CameraParams {
    pub pos: Vec3,
    pub view: Mat4,
    pub proj: Mat4,
}

pub struct FrameParams {
    pub time: f32,
    pub dt: f32,
    pub flash_alpha: f32,
    pub damage_vignette: f32,
    pub indoor_factor: f32,
    pub bullet_time: f32,
    pub player_shadow: Option<(Vec3, Vec3, Vec3, Vec3, f32)>,
    /// Flashlight, laser sight and night-ops view mode for this frame.
    pub fx: FrameFx,
}

/// Cheap CPU-side counters for `--stats` output and profiling.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub world_draws: usize,
    pub visible_draws: usize,
    pub shadow_draws: usize,
    pub viewmodel_draws: usize,
}

pub struct Renderer {
    pub ctx: RenderContext,
    pub meshes: Vec<GpuMesh>,
    pub materials: Vec<PbrMaterial>,
    pub mat_layout: wgpu::BindGroupLayout,
    pub linear_sampler: wgpu::Sampler,
    pub frame_buf: wgpu::Buffer,
    pub model_buf: wgpu::Buffer,
    pub model_align: usize,
    pub model_bg: wgpu::BindGroup,
    pub global_bg: wgpu::BindGroup,
    pub sky_bg: wgpu::BindGroup,
    pub sky_pipeline: wgpu::RenderPipeline,
    pub steam_buf: wgpu::Buffer,
    pub steam_bg: wgpu::BindGroup,
    pub steam_pipeline: wgpu::RenderPipeline,
    pub steam_vent_count: u32,
    pub pbr_pipeline: wgpu::RenderPipeline,
    pub pbr_pipeline_double_sided: wgpu::RenderPipeline,
    pub laser_beam_pipeline: wgpu::RenderPipeline,
    pub laser_impact_pipeline: wgpu::RenderPipeline,
    pub fx_bg: wgpu::BindGroup,
    pub shadows: ShadowCascadeSystem,
    pub gi: DynamicGiSystem,
    pub volumetrics: VolumetricSystem,
    pub weather: WeatherSystem,
    pub post: PostSystem,
    pub hud: Hud2d,
    pub stats: FrameStats,
    visible_world_indices: Vec<usize>,
    cascade_draw_indices: [Vec<usize>; CSM_COUNT],
    model_scratch: Vec<u8>,
    shadow_scratch: Vec<u8>,
}

impl Renderer {
    pub fn new(ctx: RenderContext) -> Self {
        // Anisotropic filtering is left at 1x: lavapipe/llvmpipe (used by our software
        // screenshot path) corrupts saturated materials with aniso > 1, and the CPU mip
        // chain below already removes most grazing-angle aliasing.
        let linear_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_wrap"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 1,
            ..Default::default()
        });

        let frame_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame_u"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let min_align = ctx.device.limits().min_uniform_buffer_offset_alignment as usize;
        let model_align = std::mem::size_of::<ModelUniform>().next_multiple_of(min_align);
        let model_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model_ring"),
            size: (model_align * MAX_DRAWS) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shadows = ShadowCascadeSystem::new(&ctx, MAX_DRAWS);
        let gi = DynamicGiSystem::new(&ctx.device);
        let weather = WeatherSystem::new(&ctx, &frame_buf, &linear_sampler);
        let mat_layout = PbrMaterial::bind_group_layout(&ctx.device);

        let global_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pbr_global_bgl"),
            entries: &[
                bgl_uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                bgl_ssbo(1, wgpu::ShaderStages::FRAGMENT),
                bgl_ssbo(2, wgpu::ShaderStages::FRAGMENT),
                bgl_depth_array(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let global_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr_global_bg"),
            layout: &global_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: gi.lights_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: gi.probe_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&shadows.array_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&shadows.sampler) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&weather.roof_view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&linear_sampler) },
            ],
        });

        let model_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<ModelUniform>() as u64),
                },
                count: None,
            }],
        });
        let model_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("model_bg"),
            layout: &model_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &model_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<ModelUniform>() as u64),
                }),
            }],
        });

        let pbr_shader = ctx.load_shader_with_common("pbr_shader", include_str!("../../../assets/shaders/pbr.wgsl"));
        let pbr_pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pbr_pl"),
            bind_group_layouts: &[Some(&global_bgl), Some(&mat_layout), Some(&model_bgl)],
            immediate_size: 0,
        });
        let pbr_pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pbr_pipeline"),
            layout: Some(&pbr_pl),
            vertex: wgpu::VertexState {
                module: &pbr_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Vertex::layout())],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &pbr_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let pbr_pipeline_double_sided = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pbr_pipeline_double_sided"),
            layout: Some(&pbr_pl),
            vertex: wgpu::VertexState {
                module: &pbr_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Vertex::layout())],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &pbr_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let sky_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky_bgl"),
            entries: &[bgl_uniform(0, wgpu::ShaderStages::FRAGMENT)],
        });
        let sky_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky_bg"),
            layout: &sky_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() }],
        });
        let sky_shader = ctx.load_shader_with_common("sky_shader", include_str!("../../../assets/shaders/sky.wgsl"));
        let sky_pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sky_pl"),
            bind_group_layouts: &[Some(&sky_bgl)],
            immediate_size: 0,
        });
        let sky_pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky_pipeline"),
            layout: Some(&sky_pl),
            vertex: wgpu::VertexState {
                module: &sky_shader,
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
                module: &sky_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        // Tactical laser: additive billboard beam + impact dot, depth-tested against the
        // opaque world so the sight terminates on the first surface.
        let laser_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("laser_bgl"),
            entries: &[bgl_uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let fx_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx_bg"),
            layout: &laser_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() }],
        });
        let laser_shader = ctx.load_shader_with_common(
            "laser_beam",
            include_str!("../../../assets/shaders/laser_beam.wgsl"),
        );
        let laser_pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("laser_pl"),
            bind_group_layouts: &[Some(&laser_bgl)],
            immediate_size: 0,
        });
        let make_laser_pipeline = |label: &str, vs: &str, fs: &str| {
            ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&laser_pl),
                vertex: wgpu::VertexState {
                    module: &laser_shader,
                    entry_point: Some(vs),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &laser_shader,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent::REPLACE,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let laser_beam_pipeline = make_laser_pipeline("laser_beam", "vs_main", "fs_main");
        let laser_impact_pipeline = make_laser_pipeline("laser_impact", "vs_impact", "fs_impact");

        let steam_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("steam_vents_ssbo"),
            size: (16 * std::mem::size_of::<[f32; 4]>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let steam_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("steam_bgl"),
            entries: &[
                bgl_uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                bgl_ssbo(1, wgpu::ShaderStages::VERTEX),
            ],
        });
        let steam_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("steam_bg"),
            layout: &steam_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: steam_buf.as_entire_binding() },
            ],
        });
        let steam_shader = ctx.load_shader_with_common("steam_plumes", include_str!("../../../assets/shaders/steam_plumes.wgsl"));
        let steam_pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("steam_pl"),
            bind_group_layouts: &[Some(&steam_bgl)],
            immediate_size: 0,
        });
        let steam_pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("steam_pipeline"),
            layout: Some(&steam_pl),
            vertex: wgpu::VertexState {
                module: &steam_shader,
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
                module: &steam_shader,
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

        // Temporary dummy post/volumetrics ordering: create post first to get depth_view
        let dummy_vol_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dummy_vol"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let dummy_vol_view = dummy_vol_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut post = PostSystem::new(&ctx, &frame_buf, &dummy_vol_view, &linear_sampler);
        let volumetrics = VolumetricSystem::new(
            &ctx,
            &frame_buf,
            &gi.lights_buf,
            &post.depth_view,
            &shadows.array_view,
            &shadows.sampler,
            &linear_sampler,
        );
        post.rebuild_bind_group(&ctx.device, &frame_buf, &volumetrics.target_view, &linear_sampler);
        let hud = Hud2d::new(&ctx);
        let shadow_align = shadows.align;

        Self {
            ctx,
            meshes: Vec::new(),
            materials: Vec::new(),
            mat_layout,
            linear_sampler,
            frame_buf,
            model_buf,
            model_align,
            model_bg,
            global_bg,
            sky_bg,
            sky_pipeline,
            steam_buf,
            steam_bg,
            steam_pipeline,
            steam_vent_count: 0,
            pbr_pipeline,
            pbr_pipeline_double_sided,
            laser_beam_pipeline,
            laser_impact_pipeline,
            fx_bg,
            shadows,
            gi,
            volumetrics,
            weather,
            post,
            hud,
            stats: FrameStats::default(),
            visible_world_indices: Vec::with_capacity(512),
            cascade_draw_indices: std::array::from_fn(|_| Vec::with_capacity(512)),
            model_scratch: Vec::with_capacity(512 * model_align),
            shadow_scratch: Vec::with_capacity(CSM_COUNT * 512 * shadow_align),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.ctx.resize(width, height);
        let (w, h) = self.ctx.size;
        self.post.resize(&self.ctx.device, w, h, &self.frame_buf, &self.volumetrics.target_view, &self.linear_sampler);
        self.volumetrics.resize(
            &self.ctx.device,
            w,
            h,
            &self.frame_buf,
            &self.gi.lights_buf,
            &self.post.depth_view,
            &self.shadows.array_view,
            &self.shadows.sampler,
            &self.linear_sampler,
        );
        self.post.rebuild_bind_group(&self.ctx.device, &self.frame_buf, &self.volumetrics.target_view, &self.linear_sampler);
    }

    pub fn add_mesh(&mut self, mesh: GpuMesh) -> usize {
        self.meshes.push(mesh);
        self.meshes.len() - 1
    }

    pub fn replace_mesh(&mut self, id: usize, mesh: GpuMesh) {
        if let Some(slot) = self.meshes.get_mut(id) {
            *slot = mesh;
        }
    }

    pub fn replace_raw_mesh(&mut self, id: usize, label: &str, verts: &[Vertex], indices: &[u32]) {
        let ds = self.meshes.get(id).is_some_and(|m| m.double_sided);
        self.replace_raw_mesh_ds(id, label, verts, indices, ds);
    }

    pub fn replace_raw_mesh_ds(
        &mut self,
        id: usize,
        label: &str,
        verts: &[Vertex],
        indices: &[u32],
        double_sided: bool,
    ) {
        let mut mesh = if verts.is_empty() || indices.is_empty() {
            GpuMesh::empty(&self.ctx.device, label)
        } else {
            GpuMesh::from_raw(&self.ctx.device, label, verts, indices)
        };
        mesh.double_sided = double_sided;
        self.replace_mesh(id, mesh);
    }

    pub fn update_mesh_vertices(&self, id: usize, verts: &[Vertex]) {
        if let Some(mesh) = self.meshes.get(id) {
            self.ctx.queue.write_buffer(&mesh.vertex_buf, 0, bytemuck::cast_slice(verts));
        }
    }

    pub fn add_material(&mut self, mat: PbrMaterial) -> usize {
        self.materials.push(mat);
        self.materials.len() - 1
    }

    pub fn set_steam_vents(&mut self, vents: &[Vec3]) {
        let count = vents.len().min(16);
        self.steam_vent_count = count as u32;
        if count > 0 {
            let mut data = vec![[0.0f32; 4]; 16];
            for (i, v) in vents.iter().take(count).enumerate() {
                data[i] = [v.x, v.y, v.z, 0.55];
            }
            self.ctx.queue.write_buffer(&self.steam_buf, 0, bytemuck::cast_slice(&data));
        }
    }

    pub fn render_frame(
        &mut self,
        cam: &CameraParams,
        frame: &FrameParams,
        occluders: &[Aabb],
        lights: &[LocalLightGpu],
        world_draws: &[DrawCmd],
        viewmodel_draws: &[DrawCmd],
    ) {
        self.render_frame_inner(cam, frame, occluders, lights, world_draws, viewmodel_draws, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn capture_frame_png(
        &mut self,
        cam: &CameraParams,
        frame: &FrameParams,
        occluders: &[Aabb],
        lights: &[LocalLightGpu],
        world_draws: &[DrawCmd],
        viewmodel_draws: &[DrawCmd],
        path: &Path,
    ) {
        self.render_frame_inner(cam, frame, occluders, lights, world_draws, viewmodel_draws, Some(path));
    }

    #[allow(clippy::too_many_arguments)]
    fn render_frame_inner(
        &mut self,
        cam: &CameraParams,
        frame: &FrameParams,
        occluders: &[Aabb],
        lights: &[LocalLightGpu],
        world_draws: &[DrawCmd],
        viewmodel_draws: &[DrawCmd],
        capture_path: Option<&Path>,
    ) {
        let (sun_dir, sun_color, sun_int, sky_zenith, sky_horizon) = self.weather.evaluate_daylight();
        self.post.update_exposure(frame.indoor_factor, sun_int, frame.dt);
        self.gi.update_and_upload(
            &self.ctx.queue,
            sun_dir,
            sun_color,
            sun_int,
            sky_zenith,
            sky_horizon,
            occluders,
            lights,
        );
        self.volumetrics.step_and_upload(&self.ctx.queue, frame.dt);

        let view_proj = cam.proj * cam.view;
        let (csm_mats, csm_splits) = ShadowCascadeSystem::compute_cascade_matrices(cam.pos, sun_dir);
        let cam_frustum = Frustum::from_view_proj(view_proj);
        let csm_frustums = csm_mats.map(Frustum::from_view_proj);

        // Precompute world-space bounding spheres and cull against camera + CSM frustums
        self.visible_world_indices.clear();
        for cvec in &mut self.cascade_draw_indices {
            cvec.clear();
        }
        let mut total_shadow_draws = 0usize;
        let max_shadow_slots = CSM_COUNT * MAX_DRAWS;

        for (di, cmd) in world_draws.iter().enumerate() {
            let Some(mesh) = self.meshes.get(cmd.mesh_id) else { continue };
            if mesh.index_count == 0 || mesh.bound_radius <= 0.0 {
                continue;
            }
            let (wc, wr) = world_sphere(cmd, mesh);
            if wr < 0.28 && wc.distance_squared(cam.pos) > 3600.0 {
                continue;
            }
            if self.visible_world_indices.len() + viewmodel_draws.len() < MAX_DRAWS
                && cam_frustum.intersects_sphere(wc, wr)
            {
                self.visible_world_indices.push(di);
            }
            if cmd.cast_shadow && wr >= 0.16 {
                for (ci, cf) in csm_frustums.iter().enumerate() {
                    if total_shadow_draws < max_shadow_slots && cf.intersects_sphere(wc, wr) {
                        self.cascade_draw_indices[ci].push(di);
                        total_shadow_draws += 1;
                    }
                }
            }
        }

        // Sort visible draws by (double_sided, material_id, mesh_id) to minimize GPU state & bind-group switches
        self.visible_world_indices.sort_unstable_by_key(|&di| {
            let cmd = &world_draws[di];
            let ds = self.meshes[cmd.mesh_id].double_sided;
            (ds, cmd.material_id, cmd.mesh_id)
        });

        let (ps_a, ps_b, pf_l, pf_r) = if let Some((hips, head, fl, fr, ground_y)) = frame.player_shadow {
            (
                [hips.x, hips.y, hips.z, 1.0],
                [head.x, head.y, head.z, 0.24],
                [fl.x, fl.y, fl.z, ground_y],
                [fr.x, fr.y, fr.z, frame.bullet_time],
            )
        } else {
            ([0.0; 4], [0.0; 4], [0.0; 4], [0.0, 0.0, 0.0, frame.bullet_time])
        };

        let (laser_a, laser_b) = match frame.fx.laser {
            Some(l) => (
                [l.start.x, l.start.y, l.start.z, l.intensity],
                [l.end.x, l.end.y, l.end.z, if l.ir { 1.0 } else { 0.0 }],
            ),
            None => ([0.0; 4], [0.0; 4]),
        };
        let (spot_pos, spot_dir, spot_color) = match frame.fx.spot {
            Some(s) => (
                [s.pos.x, s.pos.y, s.pos.z, s.range],
                [s.dir.x, s.dir.y, s.dir.z, s.outer_cos.clamp(0.0, 1.0)],
                [s.color.x, s.color.y, s.color.z, s.intensity],
            ),
            None => ([0.0; 4], [0.0, 0.0, -1.0, 0.0], [0.0; 4]),
        };
        let weather_params = [
            self.weather.mode.code(),
            self.weather.precipitation(),
            self.weather.wind.x,
            self.weather.wetness(),
        ];

        let frame_u = FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            view: cam.view.to_cols_array_2d(),
            cam_pos: [cam.pos.x, cam.pos.y, cam.pos.z, frame.time],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, sun_int],
            sun_color: [sun_color.x, sun_color.y, sun_color.z, self.weather.time_of_day],
            sky_zenith: [sky_zenith.x, sky_zenith.y, sky_zenith.z, self.weather.precipitation()],
            sky_horizon: [sky_horizon.x, sky_horizon.y, sky_horizon.z, self.post.current_exposure],
            flash_params: [
                frame.flash_alpha,
                frame.damage_vignette,
                frame.indoor_factor,
                if self.post.fxaa_enabled { 1.0 } else { 0.0 },
            ],
            post_params: [
                self.post.streak_strength,
                self.post.grain_strength,
                if self.post.grade_enabled { 1.0 } else { 0.0 },
                frame.fx.view_mode.code(),
            ],
            cascade_splits: csm_splits,
            cascade_mats: csm_mats.map(|m| m.to_cols_array_2d()),
            probe_grid_min: [PROBE_GRID_MIN.x, PROBE_GRID_MIN.y, PROBE_GRID_MIN.z, PROBE_CELL_SIZE],
            probe_grid_dims: [PROBE_DIMS[0], PROBE_DIMS[1], PROBE_DIMS[2], lights.len().min(64) as u32],
            smoke_bounds_min: [
                self.volumetrics.bounds_min.x,
                self.volumetrics.bounds_min.y,
                self.volumetrics.bounds_min.z,
                if self.volumetrics.active_center.is_some() { 1.0 } else { 0.0 },
            ],
            smoke_bounds_size: [SMOKE_WORLD_SIZE.x, SMOKE_WORLD_SIZE.y, SMOKE_WORLD_SIZE.z, 1.4],
            player_shadow_a: ps_a,
            player_shadow_b: ps_b,
            player_foot_l: pf_l,
            player_foot_r: pf_r,
            laser_a,
            laser_b,
            spot_pos,
            spot_dir,
            spot_color,
            weather: weather_params,
        };
        self.ctx.queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame_u));

        let visible_world_count = self.visible_world_indices.len();
        self.stats = FrameStats {
            world_draws: world_draws.len(),
            visible_draws: visible_world_count + viewmodel_draws.len(),
            shadow_draws: total_shadow_draws,
            viewmodel_draws: viewmodel_draws.len(),
        };
        let total_draws = (visible_world_count + viewmodel_draws.len()).min(MAX_DRAWS);
        self.model_scratch.resize(total_draws * self.model_align, 0);
        for (slot, &di) in self.visible_world_indices.iter().enumerate() {
            let cmd = &world_draws[di];
            let mu = ModelUniform {
                model: cmd.model.to_cols_array_2d(),
                tint_snow: [cmd.tint.x, cmd.tint.y, cmd.tint.z, cmd.snow_weight],
            };
            let off = slot * self.model_align;
            self.model_scratch[off..off + std::mem::size_of::<ModelUniform>()]
                .copy_from_slice(bytemuck::bytes_of(&mu));
        }
        for (vi, cmd) in viewmodel_draws.iter().enumerate() {
            let slot = visible_world_count + vi;
            if slot >= total_draws {
                break;
            }
            let mu = ModelUniform {
                model: cmd.model.to_cols_array_2d(),
                tint_snow: [cmd.tint.x, cmd.tint.y, cmd.tint.z, cmd.snow_weight],
            };
            let off = slot * self.model_align;
            self.model_scratch[off..off + std::mem::size_of::<ModelUniform>()]
                .copy_from_slice(bytemuck::bytes_of(&mu));
        }
        if total_draws > 0 {
            self.ctx.queue.write_buffer(&self.model_buf, 0, &self.model_scratch[..total_draws * self.model_align]);
        }

        // Upload culled CSM shadow uniforms into reusable scratch buffer
        self.shadow_scratch.resize(total_shadow_draws * self.shadows.align, 0);
        let mut shadow_cursor = 0usize;
        for (ci, cmat) in csm_mats.iter().enumerate() {
            for &di in &self.cascade_draw_indices[ci] {
                let cmd = &world_draws[di];
                let su = ShadowDrawUniform {
                    light_view_proj: cmat.to_cols_array_2d(),
                    model: cmd.model.to_cols_array_2d(),
                };
                let off = shadow_cursor * self.shadows.align;
                self.shadow_scratch[off..off + std::mem::size_of::<ShadowDrawUniform>()]
                    .copy_from_slice(bytemuck::bytes_of(&su));
                shadow_cursor += 1;
            }
        }
        if total_shadow_draws > 0 {
            self.ctx.queue.write_buffer(
                &self.shadows.uniform_buf,
                0,
                &self.shadow_scratch[..total_shadow_draws * self.shadows.align],
            );
        }

        let (w, h) = self.ctx.size;
        let capture_tex = capture_path.map(|_| {
            self.ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("capture_tex"),
                size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.ctx.config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        });

        let surface_output = if capture_tex.is_none() {
            match self.ctx.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => Some(t),
                _ => {
                    self.ctx.resize(self.ctx.size.0, self.ctx.size.1);
                    return;
                }
            }
        } else {
            None
        };
        let swap_view = if let Some(ref ctex) = capture_tex {
            ctex.create_view(&wgpu::TextureViewDescriptor::default())
        } else {
            surface_output.as_ref().unwrap().texture.create_view(&wgpu::TextureViewDescriptor::default())
        };
        let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame_enc"),
        });

        // 1. Snow compute update (skip when snow is disabled on dry maps)
        if self.weather.precipitation() > 0.001 {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("snow_compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.weather.compute_pipeline);
            cpass.set_bind_group(0, &self.weather.compute_bg, &[]);
            cpass.dispatch_workgroups((SNOW_PARTICLES as u32 + 63) / 64, 1, 1);
        }

        // 2. CSM 4-cascade shadow passes (frustum-culled per cascade)
        let mut shadow_pass_cursor = 0usize;
        for (ci, cview) in self.shadows.cascade_views.iter().enumerate() {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("csm_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: cview,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&self.shadows.pipeline);
            let mut last_mesh = usize::MAX;
            for &di in &self.cascade_draw_indices[ci] {
                let cmd = &world_draws[di];
                let mesh = &self.meshes[cmd.mesh_id];
                let off = (shadow_pass_cursor * self.shadows.align) as u32;
                shadow_pass_cursor += 1;
                rpass.set_bind_group(0, &self.shadows.bind_group, &[off]);
                if cmd.mesh_id != last_mesh {
                    rpass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                    rpass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    last_mesh = cmd.mesh_id;
                }
                rpass.draw_indexed(0..mesh.index_count, 0, 0..1);
            }
        }

        // 3. Main HDR World + Sky + Snow Pass
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hdr_world"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.post.hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.post.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            rpass.set_pipeline(&self.pbr_pipeline);
            rpass.set_bind_group(0, &self.global_bg, &[]);
            let mut last_ds = false;
            let mut last_mat = usize::MAX;
            let mut last_mesh = usize::MAX;
            for (slot, &di) in self.visible_world_indices.iter().enumerate() {
                let cmd = &world_draws[di];
                let mesh = &self.meshes[cmd.mesh_id];
                let mat = &self.materials[cmd.material_id];
                if mesh.double_sided != last_ds {
                    rpass.set_pipeline(if mesh.double_sided {
                        &self.pbr_pipeline_double_sided
                    } else {
                        &self.pbr_pipeline
                    });
                    last_ds = mesh.double_sided;
                }
                let off = (slot * self.model_align) as u32;
                if cmd.material_id != last_mat {
                    rpass.set_bind_group(1, &mat.bind_group, &[]);
                    last_mat = cmd.material_id;
                }
                rpass.set_bind_group(2, &self.model_bg, &[off]);
                if cmd.mesh_id != last_mesh {
                    rpass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                    rpass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    last_mesh = cmd.mesh_id;
                }
                rpass.draw_indexed(0..mesh.index_count, 0, 0..1);
            }

            // Sky behind geometry
            rpass.set_pipeline(&self.sky_pipeline);
            rpass.set_bind_group(0, &self.sky_bg, &[]);
            rpass.draw(0..3, 0..1);

            // Outdoor Snow Particles (skip on dry maps)
            if self.weather.precipitation() > 0.001 {
                rpass.set_pipeline(&self.weather.render_pipeline);
                rpass.set_bind_group(0, &self.weather.render_bg, &[]);
                rpass.draw(0..6, 0..SNOW_PARTICLES as u32);
            }

            // Translucent steaming manhole plumes
            if self.steam_vent_count > 0 {
                rpass.set_pipeline(&self.steam_pipeline);
                rpass.set_bind_group(0, &self.steam_bg, &[]);
                rpass.draw(0..6, 0..self.steam_vent_count * 12);
            }

            // Tactical laser sight: additive beam + impact dot, depth-tested so it
            // terminates on the first opaque surface.
            if let Some(laser) = &frame.fx.laser {
                if laser.intensity > 0.001 && laser.start.distance_squared(laser.end) > 0.0025 {
                    rpass.set_bind_group(0, &self.fx_bg, &[]);
                    rpass.set_pipeline(&self.laser_beam_pipeline);
                    rpass.draw(0..6, 0..1);
                    rpass.set_pipeline(&self.laser_impact_pipeline);
                    rpass.draw(0..6, 0..1);
                }
            }
        }

        // 4. Froxel Volumetric Lighting + 3D Smoke Pass
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vol_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.volumetrics.target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&self.volumetrics.pipeline);
            rpass.set_bind_group(0, self.volumetrics.bind_group.as_ref().unwrap(), &[]);
            rpass.draw(0..3, 0..1);
        }

        // 5. Viewmodel Pass (depth cleared so gun never clips walls, rendered before tonemap)
        if !viewmodel_draws.is_empty() {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewmodel_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.post.hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.post.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&self.pbr_pipeline);
            rpass.set_bind_group(0, &self.global_bg, &[]);
            for (vi, cmd) in viewmodel_draws.iter().enumerate() {
                let idx = visible_world_count + vi;
                if idx >= total_draws {
                    break;
                }
                let mesh = &self.meshes[cmd.mesh_id];
                let mat = &self.materials[cmd.material_id];
                let off = (idx * self.model_align) as u32;
                rpass.set_bind_group(1, &mat.bind_group, &[]);
                rpass.set_bind_group(2, &self.model_bg, &[off]);
                rpass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                rpass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..mesh.index_count, 0, 0..1);
            }
        }

        // 5.5. Half-Res GTAO + Contact Shadows + 5-Mip Dual-Kawase HDR Bloom
        self.post.render_pre_passes(&mut encoder);

        // 6. Post-Process (GTAO + Bloom + Volumetrics + ACES + FXAA + RCAS) + 2D HUD
        // 6a. HDR scene -> tonemapped display-referred LDR buffer
        self.post.render_composite(&mut encoder);

        // 6b. LDR grade (FXAA + RCAS + colour grade + grain) -> swapchain, HUD on top
        {
            let mut rpass = self.post.begin_grade_pass(&mut encoder, &swap_view);
            self.hud.render(&self.ctx.queue, &mut rpass, self.ctx.size);
        }

        if let (Some(ctex), Some(out_path)) = (capture_tex, capture_path) {
            let cw = w.max(1);
            let ch = h.max(1);
            let unpadded_bpr = cw * 4;
            let padded_bpr = unpadded_bpr.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let staging = self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("capture_staging"),
                size: (padded_bpr * ch) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &ctex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_bpr),
                        rows_per_image: Some(ch),
                    },
                },
                wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
            );
            self.ctx.queue.submit(std::iter::once(encoder.finish()));
            let slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            let _ = self.ctx.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            if let Ok(Ok(())) = rx.recv() {
                if let Ok(mapped) = slice.get_mapped_range() {
                    let is_bgra = matches!(
                        self.ctx.config.format,
                        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
                    );
                    let mut rgba = vec![0u8; (cw * ch * 4) as usize];
                    for row in 0..ch as usize {
                        let src = &mapped[row * padded_bpr as usize..row * padded_bpr as usize + unpadded_bpr as usize];
                        let dst = &mut rgba[row * unpadded_bpr as usize..(row + 1) * unpadded_bpr as usize];
                        dst.copy_from_slice(src);
                        if is_bgra {
                            for px in dst.chunks_exact_mut(4) {
                                px.swap(0, 2);
                            }
                        }
                    }
                    drop(mapped);
                    if let Err(e) = image::save_buffer(out_path, &rgba, cw, ch, image::ColorType::Rgba8) {
                        eprintln!("Failed to save screenshot {}: {e}", out_path.display());
                    } else {
                        println!("Saved screenshot to {}", out_path.display());
                    }
                }
                staging.unmap();
            }
        } else {
            self.ctx.queue.submit(std::iter::once(encoder.finish()));
            if let Some(output) = surface_output {
                self.ctx.queue.present(output);
            }
        }
    }
}

fn bgl_uniform(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bgl_ssbo(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bgl_depth_array(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    }
}

struct Frustum {
    planes: [Vec4; 6],
}

impl Frustum {
    fn from_view_proj(vp: Mat4) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);
        let raw = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2];
        let planes = raw.map(|p| {
            let len = Vec3::new(p.x, p.y, p.z).length().max(1e-6);
            p / len
        });
        Self { planes }
    }

    #[inline]
    fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        for p in &self.planes {
            if p.x * center.x + p.y * center.y + p.z * center.z + p.w < -radius {
                return false;
            }
        }
        true
    }
}

#[inline]
fn world_sphere(cmd: &DrawCmd, mesh: &GpuMesh) -> (Vec3, f32) {
    let center = cmd.model.transform_point3(mesh.bound_center);
    let sx = cmd.model.x_axis.truncate().length_squared();
    let sy = cmd.model.y_axis.truncate().length_squared();
    let sz = cmd.model.z_axis.truncate().length_squared();
    let max_s = sx.max(sy).max(sz).sqrt();
    (center, mesh.bound_radius * max_s)
}
