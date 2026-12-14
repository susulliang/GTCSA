use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use crate::context::RenderContext;
use crate::mesh::Vertex;

pub const CSM_RES: u32 = 2048;
pub const CSM_COUNT: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ShadowDrawUniform {
    pub light_view_proj: [[f32; 4]; 4],
    pub model: [[f32; 4]; 4],
}

/// 4-cascade texel-snapped directional shadow map system.
pub struct ShadowCascadeSystem {
    pub texture: wgpu::Texture,
    pub array_view: wgpu::TextureView,
    pub cascade_views: [wgpu::TextureView; CSM_COUNT],
    pub sampler: wgpu::Sampler,
    pub pipeline: wgpu::RenderPipeline,
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub uniform_buf: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
    pub align: usize,
}

impl ShadowCascadeSystem {
    pub fn new(ctx: &RenderContext, max_draws: usize) -> Self {
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("csm_depth_array"),
            size: wgpu::Extent3d {
                width: CSM_RES,
                height: CSM_RES,
                depth_or_array_layers: CSM_COUNT as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });

        let array_view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        let cascade_views = std::array::from_fn(|i| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: i as u32,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });

        let sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("csm_cmp_sampler"),
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let bind_group_layout = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("csm_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<ShadowDrawUniform>() as u64),
                },
                count: None,
            }],
        });

        let min_align = ctx.device.limits().min_uniform_buffer_offset_alignment as usize;
        let align = std::mem::size_of::<ShadowDrawUniform>().next_multiple_of(min_align);
        let buf_size = (align * max_draws * CSM_COUNT).max(align);
        let uniform_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("csm_uniform_ring"),
            size: buf_size as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("csm_bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &uniform_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<ShadowDrawUniform>() as u64),
                }),
            }],
        });

        let shader = ctx.load_shader_standalone("shadow_shader", include_str!("../../../assets/shaders/shadow.wgsl"));
        let pl_layout = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("csm_pl_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("csm_pipeline"),
            layout: Some(&pl_layout),
            vertex: wgpu::VertexState {
                module: &shader,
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
                bias: wgpu::DepthBiasState {
                    constant: 1,
                    slope_scale: 1.0,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });

        Self {
            texture,
            array_view,
            cascade_views,
            sampler,
            pipeline,
            bind_group_layout,
            uniform_buf,
            bind_group,
            align,
        }
    }

    pub fn compute_cascade_matrices(cam_pos: Vec3, sun_dir: Vec3) -> ([Mat4; CSM_COUNT], [f32; 4]) {
        let radii = [9.5f32, 24.0, 50.0, 95.0];
        let splits = [8.5f32, 22.0, 48.0, 95.0];
        let dir = sun_dir.normalize_or_zero();
        let up = if dir.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
        let light_view_rot = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, -dir, up);

        let mats = std::array::from_fn(|i| {
            let r = radii[i];
            let texel_size = (r * 2.0) / CSM_RES as f32;
            let mut center_ls = (light_view_rot * cam_pos.extend(1.0)).truncate();
            center_ls.x = (center_ls.x / texel_size).floor() * texel_size;
            center_ls.y = (center_ls.y / texel_size).floor() * texel_size;
            let snapped_center = (light_view_rot.inverse() * center_ls.extend(1.0)).truncate();

            let view = glam::camera::rh::view::look_at_mat4(snapped_center + dir * 75.0, snapped_center, up);
            let proj = glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 1.0, 160.0);
            proj * view
        });
        (mats, splits)
    }
}
