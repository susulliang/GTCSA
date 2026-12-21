use crate::context::RenderContext;
use crate::mesh::Vertex;
use crate::renderer::{GpuInstanceData, InstanceBuffer};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

pub const CSM_RES: u32 = 2048;
pub const CSM_COUNT: usize = 4;
/// Cascade radii (metres) for 4 active cascades.
const CASCADE_RADII: [f32; CSM_COUNT] = [9.5, 24.0, 50.0, 95.0];
/// Cascade split distances used by the shader, matching `CASCADE_RADII`.
const CASCADE_SPLITS: [f32; 4] = [8.5, 22.0, 48.0, 95.0];

/// Per-cascade light matrix. Model matrices live in the instance storage buffer.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ShadowCascadeUniform {
    pub light_view_proj: [[f32; 4]; 4],
}

/// 4-cascade texel-snapped directional shadow map system.
///
/// The texture always owns `CSM_COUNT` array layers so bind groups stay valid;
/// the active preset decides how many layers are rendered and which resolution
/// the array uses. `apply_quality` recreates the texture in place when the
/// requested resolution changes, which is the only GPU reconfiguration needed.
pub struct ShadowCascadeSystem {
    pub texture: wgpu::Texture,
    pub array_view: wgpu::TextureView,
    pub cascade_views: [wgpu::TextureView; CSM_COUNT],
    pub sampler: wgpu::Sampler,
    /// Filtering sampler shared with the colour pass; the masked depth variant
    /// samples albedo through it so both passes resolve the same texel.
    pub linear_sampler: wgpu::Sampler,
    pub pipeline: wgpu::RenderPipeline,
    /// Depth pipeline for masked cutout casters (leaf cards). It samples the
    /// material albedo and discards below the colour pass cutoff, so foliage
    /// shadows follow the leaf mask instead of the card quad.
    pub masked_pipeline: wgpu::RenderPipeline,
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub uniform_buf: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
    pub align: usize,
    /// Growable model storage buffer bound at `@binding(1)`.
    pub instances: InstanceBuffer,
    /// Current shadow-map edge length in texels.
    pub resolution: u32,
}

impl ShadowCascadeSystem {
    pub fn new(
        ctx: &RenderContext,
        resolution: u32,
        mat_layout: &wgpu::BindGroupLayout,
        linear_sampler: &wgpu::Sampler,
    ) -> Self {
        let resolution = resolution.max(1);
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("csm_depth_array"),
            size: wgpu::Extent3d {
                width: resolution,
                height: resolution,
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

        let bind_group_layout =
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("csm_bgl"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::VERTEX,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: true,
                                min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                                    ShadowCascadeUniform,
                                >(
                                )
                                    as u64),
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::VERTEX,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Storage { read_only: true },
                                has_dynamic_offset: false,
                                min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                                    GpuInstanceData,
                                >(
                                )
                                    as u64),
                            },
                            count: None,
                        },
                        // Linear sampler for the masked depth variant. Only that
                        // fragment shader reads it; the vertex-only pipeline
                        // leaves the binding unused.
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                    ],
                });

        let min_align = ctx.device.limits().min_uniform_buffer_offset_alignment as usize;
        let align = std::mem::size_of::<ShadowCascadeUniform>().next_multiple_of(min_align);
        let buf_size = (align * CSM_COUNT).max(align);
        let uniform_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("csm_uniforms"),
            size: buf_size as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instances = InstanceBuffer::new(
            &ctx.device,
            "csm_instances",
            crate::renderer::INITIAL_INSTANCE_CAPACITY,
        );

        let bind_group = Self::build_bind_group(
            &ctx.device,
            &bind_group_layout,
            &uniform_buf,
            &instances.buffer,
            linear_sampler,
        );

        let shader = ctx.load_shader_standalone(
            "shadow_shader",
            include_str!("../../../assets/shaders/shadow.wgsl"),
        );
        let pl_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("csm_pl_layout"),
                bind_group_layouts: &[Some(&bind_group_layout)],
                immediate_size: 0,
            });

        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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

        // Masked depth variant: same cascade group plus the material group, so
        // the fragment stage can sample the albedo alpha at the card's UV.
        let masked_shader = ctx.load_shader_standalone(
            "shadow_masked_shader",
            include_str!("../../../assets/shaders/shadow_masked.wgsl"),
        );
        let masked_pl_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("csm_masked_pl_layout"),
                bind_group_layouts: &[Some(&bind_group_layout), Some(mat_layout)],
                immediate_size: 0,
            });
        let masked_pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("csm_masked_pipeline"),
                layout: Some(&masked_pl_layout),
                vertex: wgpu::VertexState {
                    module: &masked_shader,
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
                fragment: Some(wgpu::FragmentState {
                    module: &masked_shader,
                    entry_point: Some("fs_main"),
                    targets: &[],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            });

        Self {
            texture,
            array_view,
            cascade_views,
            sampler,
            linear_sampler: linear_sampler.clone(),
            pipeline,
            masked_pipeline,
            bind_group_layout,
            uniform_buf,
            bind_group,
            align,
            instances,
            resolution,
        }
    }

    fn build_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform_buf: &wgpu::Buffer,
        instance_buf: &wgpu::Buffer,
        linear_sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("csm_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: uniform_buf,
                        offset: 0,
                        size: wgpu::BufferSize::new(
                            std::mem::size_of::<ShadowCascadeUniform>() as u64
                        ),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instance_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(linear_sampler),
                },
            ],
        })
    }

    /// Uploads this frame's shadow instances, growing the storage buffer when a
    /// frame needs more room than the previous one.
    pub fn write_instances(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &[GpuInstanceData],
    ) {
        if self.instances.write(device, queue, data) {
            self.bind_group = Self::build_bind_group(
                device,
                &self.bind_group_layout,
                &self.uniform_buf,
                &self.instances.buffer,
                &self.linear_sampler,
            );
        }
    }

    /// Recreates the shadow array at a new resolution. Returns `true` when the
    /// texture views changed, so the renderer knows to rebuild its bind groups.
    pub fn apply_quality(&mut self, device: &wgpu::Device, resolution: u32) -> bool {
        let resolution = resolution.max(1);
        if resolution == self.resolution {
            return false;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("csm_depth_array"),
            size: wgpu::Extent3d {
                width: resolution,
                height: resolution,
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
        self.array_view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        self.cascade_views = std::array::from_fn(|i| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: i as u32,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        self.texture = texture;
        self.resolution = resolution;
        true
    }

    /// Computes texel-snapped light matrices. `cascades` controls how many
    /// entries are meaningful; unused entries mirror the last active cascade so
    /// the shader's fixed-size `array<mat4x4, 4>` never indexes uninitialised data.
    pub fn compute_cascade_matrices(
        cam_pos: Vec3,
        sun_dir: Vec3,
        resolution: u32,
        cascades: u32,
    ) -> ([Mat4; CSM_COUNT], [f32; 4]) {
        let resolution = resolution.max(1) as f32;
        let active = cascades.clamp(1, CSM_COUNT as u32) as usize;
        let dir = sun_dir.normalize_or_zero();
        let up = if dir.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
        let light_view_rot = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, -dir, up);

        let mut mats = [Mat4::IDENTITY; CSM_COUNT];
        for i in 0..active {
            let r = CASCADE_RADII[i.min(CSM_COUNT - 1)];
            let texel_size = (r * 2.0) / resolution;
            let mut center_ls = (light_view_rot * cam_pos.extend(1.0)).truncate();
            center_ls.x = (center_ls.x / texel_size).floor() * texel_size;
            center_ls.y = (center_ls.y / texel_size).floor() * texel_size;
            let snapped_center = (light_view_rot.inverse() * center_ls.extend(1.0)).truncate();

            let view = glam::camera::rh::view::look_at_mat4(
                snapped_center + dir * 75.0,
                snapped_center,
                up,
            );
            let proj = glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 1.0, 160.0);
            mats[i] = proj * view;
        }
        for i in active..CSM_COUNT {
            mats[i] = mats[active - 1];
        }
        // For 2 cascades the shader only reads splits.x; the remaining slots still
        // hold the 4-cascade ladder so a runtime switch to 4 is instant.
        let splits = CASCADE_SPLITS;
        (mats, splits)
    }
}

#[cfg(test)]
mod masked_shader_tests {
    /// The masked CSM shader is compiled by the GPU at runtime, which a CI box
    /// without Vulkan cannot reach. Parse it with the same naga frontend wgpu
    /// uses so a syntax or binding slip fails here instead of on a GPU host.
    #[test]
    fn masked_shadow_shader_parses_and_cuts_at_the_colour_cutoff() {
        let source = include_str!("../../../assets/shaders/shadow_masked.wgsl");
        let module =
            naga::front::wgsl::parse_str(source).expect("shadow_masked.wgsl does not parse");
        let mut entries: Vec<(&str, naga::ShaderStage)> = module
            .entry_points
            .iter()
            .map(|entry| (entry.name.as_str(), entry.stage))
            .collect();
        entries.sort_by_key(|(name, _)| *name);
        assert_eq!(
            entries,
            vec![
                ("fs_main", naga::ShaderStage::Fragment),
                ("vs_main", naga::ShaderStage::Vertex),
            ]
        );
        // The cutoff must match `pbr.wgsl`, or leaves would cast shadows for
        // texels the colour pass discarded.
        let colour = include_str!("../../../assets/shaders/pbr.wgsl");
        assert!(colour.contains("alb_s.a < 0.45"));
        assert!(source.contains("ALPHA_CUTOFF: f32 = 0.45"));
        // Colour and shadow sample the same albedo at the same interpolated UV.
        assert!(source.contains("textureSample(t_albedo, s_linear, in.uv)"));
        assert!(source.contains("@group(1) @binding(0) var t_albedo"));
    }
}
