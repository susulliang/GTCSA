use crate::context::RenderContext;

const BLOOM_MIPS: usize = 5;

/// HDR color/depth targets, 5-mip Dual-Kawase Bloom, Half-Res GTAO + Contact Shadows,
/// indoor/outdoor eye-adaptation exposure, ACES tonemap, FXAA, and RCAS sharpening.
pub struct PostSystem {
    pub hdr_tex: wgpu::Texture,
    pub hdr_view: wgpu::TextureView,
    pub depth_tex: wgpu::Texture,
    pub depth_view: wgpu::TextureView,

    pub bloom_mips: Vec<(wgpu::Texture, wgpu::TextureView)>,
    pub bloom_bgl: wgpu::BindGroupLayout,
    pub bloom_karis_pipeline: wgpu::RenderPipeline,
    pub bloom_down_pipeline: wgpu::RenderPipeline,
    pub bloom_up_pipeline: wgpu::RenderPipeline,
    pub bloom_down_bgs: Vec<wgpu::BindGroup>,
    pub bloom_up_bgs: Vec<wgpu::BindGroup>,

    pub ao_raw_tex: wgpu::Texture,
    pub ao_raw_view: wgpu::TextureView,
    pub ao_blur_tex: wgpu::Texture,
    pub ao_blur_view: wgpu::TextureView,
    pub ao_bgl: wgpu::BindGroupLayout,
    pub ao_pipeline: wgpu::RenderPipeline,
    pub ao_blur_pipeline: wgpu::RenderPipeline,
    pub ao_raw_bg: Option<wgpu::BindGroup>,
    pub ao_blur_bg: Option<wgpu::BindGroup>,

    pub pipeline: wgpu::RenderPipeline,
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub bind_group: Option<wgpu::BindGroup>,
    pub current_exposure: f32,
    pub fxaa_enabled: bool,
}

impl PostSystem {
    pub fn new(
        ctx: &RenderContext,
        frame_buf: &wgpu::Buffer,
        vol_view: &wgpu::TextureView,
        linear_sampler: &wgpu::Sampler,
    ) -> Self {
        let (hdr_tex, hdr_view, depth_tex, depth_view) = create_targets(&ctx.device, ctx.size.0, ctx.size.1);
        let bloom_mips = create_bloom_mips(&ctx.device, ctx.size.0, ctx.size.1);
        let (ao_raw_tex, ao_raw_view, ao_blur_tex, ao_blur_view) = create_ao_targets(&ctx.device, ctx.size.0, ctx.size.1);

        // Dual-Kawase Bloom pipelines
        let bloom_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom_bgl"),
            entries: &[
                tex2d_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bloom_shader = ctx.load_shader_with_common("bloom", include_str!("../../../assets/shaders/bloom.wgsl"));
        let bloom_pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bloom_pl"),
            bind_group_layouts: &[Some(&bloom_bgl)],
            immediate_size: 0,
        });
        let bloom_karis_pipeline = make_fs_pipeline(&ctx.device, "bloom_karis", &bloom_pl, &bloom_shader, "fs_downsample_karis", wgpu::TextureFormat::Rgba16Float, None);
        let bloom_down_pipeline = make_fs_pipeline(&ctx.device, "bloom_down", &bloom_pl, &bloom_shader, "fs_downsample", wgpu::TextureFormat::Rgba16Float, None);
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

        // Half-Res GTAO + Contact Shadows + Bilateral Blur pipelines
        let ao_bgl = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
        let ao_shader = ctx.load_shader_with_common("gtao", include_str!("../../../assets/shaders/gtao.wgsl"));
        let ao_pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ao_pl"),
            bind_group_layouts: &[Some(&ao_bgl)],
            immediate_size: 0,
        });
        let ao_pipeline = make_fs_pipeline(&ctx.device, "gtao_contact", &ao_pl, &ao_shader, "fs_gtao_contact", wgpu::TextureFormat::Rgba8Unorm, None);
        let ao_blur_pipeline = make_fs_pipeline(&ctx.device, "gtao_blur", &ao_pl, &ao_shader, "fs_ao_blur", wgpu::TextureFormat::Rgba8Unorm, None);

        // Final Composite + ACES + FXAA + RCAS
        let bind_group_layout = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post_bgl"),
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
                tex2d_entry(1),
                tex2d_entry(2),
                tex2d_entry(3),
                tex2d_entry(4),
                depth_entry(5),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let shader = ctx.load_shader_with_common(
            "post_tonemap_fxaa",
            include_str!("../../../assets/shaders/post_tonemap_fxaa.wgsl"),
        );
        let pl = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post_pl"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = make_fs_pipeline(&ctx.device, "post_pipeline", &pl, &shader, "fs_main", ctx.config.format, None);

        let mut post = Self {
            hdr_tex,
            hdr_view,
            depth_tex,
            depth_view,
            bloom_mips,
            bloom_bgl,
            bloom_karis_pipeline,
            bloom_down_pipeline,
            bloom_up_pipeline,
            bloom_down_bgs: Vec::new(),
            bloom_up_bgs: Vec::new(),
            ao_raw_tex,
            ao_raw_view,
            ao_blur_tex,
            ao_blur_view,
            ao_bgl,
            ao_pipeline,
            ao_blur_pipeline,
            ao_raw_bg: None,
            ao_blur_bg: None,
            pipeline,
            bind_group_layout,
            bind_group: None,
            current_exposure: 1.0,
            fxaa_enabled: true,
        };
        post.rebuild_bind_group(&ctx.device, frame_buf, vol_view, linear_sampler);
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
        let (ht, hv, dt, dv) = create_targets(device, w, h);
        self.hdr_tex = ht;
        self.hdr_view = hv;
        self.depth_tex = dt;
        self.depth_view = dv;
        self.bloom_mips = create_bloom_mips(device, w, h);
        let (rt, rv, bt, bv) = create_ao_targets(device, w, h);
        self.ao_raw_tex = rt;
        self.ao_raw_view = rv;
        self.ao_blur_tex = bt;
        self.ao_blur_view = bv;
        self.rebuild_bind_group(device, frame_buf, vol_view, linear_sampler);
    }

    pub fn rebuild_bind_group(
        &mut self,
        device: &wgpu::Device,
        frame_buf: &wgpu::Buffer,
        vol_view: &wgpu::TextureView,
        linear_sampler: &wgpu::Sampler,
    ) {
        self.bloom_down_bgs.clear();
        self.bloom_down_bgs.push(make_bloom_bg(device, &self.bloom_bgl, &self.hdr_view, linear_sampler));
        for i in 0..(BLOOM_MIPS - 1) {
            self.bloom_down_bgs.push(make_bloom_bg(device, &self.bloom_bgl, &self.bloom_mips[i].1, linear_sampler));
        }
        self.bloom_up_bgs.clear();
        for i in 1..BLOOM_MIPS {
            self.bloom_up_bgs.push(make_bloom_bg(device, &self.bloom_bgl, &self.bloom_mips[i].1, linear_sampler));
        }

        self.ao_raw_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ao_raw_bg"),
            layout: &self.ao_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.depth_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.ao_blur_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(linear_sampler) },
            ],
        }));
        self.ao_blur_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ao_blur_bg"),
            layout: &self.ao_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.depth_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.ao_raw_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(linear_sampler) },
            ],
        }));

        self.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.hdr_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(vol_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.bloom_mips[0].1) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&self.ao_blur_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.depth_view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(linear_sampler) },
            ],
        }));
    }

    /// Runs Half-Res GTAO + Contact Shadows, Bilateral Blur, and 5-Mip Dual-Kawase HDR Bloom.
    pub fn render_pre_passes(&self, encoder: &mut wgpu::CommandEncoder) {
        if let (Some(raw_bg), Some(blur_bg)) = (&self.ao_raw_bg, &self.ao_blur_bg) {
            run_fs_pass(encoder, "gtao_contact_pass", &self.ao_raw_view, &self.ao_pipeline, raw_bg, wgpu::LoadOp::Clear(wgpu::Color::WHITE));
            run_fs_pass(encoder, "gtao_blur_pass", &self.ao_blur_view, &self.ao_blur_pipeline, blur_bg, wgpu::LoadOp::Clear(wgpu::Color::WHITE));
        }
        // Bloom Downsample (mip 0 uses Karis + soft threshold)
        run_fs_pass(encoder, "bloom_karis", &self.bloom_mips[0].1, &self.bloom_karis_pipeline, &self.bloom_down_bgs[0], wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        for i in 1..BLOOM_MIPS {
            run_fs_pass(encoder, "bloom_down", &self.bloom_mips[i].1, &self.bloom_down_pipeline, &self.bloom_down_bgs[i], wgpu::LoadOp::Clear(wgpu::Color::BLACK));
        }
        // Bloom Upsample (additive tent filter from mip 4 -> mip 0)
        for i in (0..(BLOOM_MIPS - 1)).rev() {
            run_fs_pass(encoder, "bloom_up", &self.bloom_mips[i].1, &self.bloom_up_pipeline, &self.bloom_up_bgs[i], wgpu::LoadOp::Load);
        }
    }

    /// Smoothly adapts eye exposure between bright snowy outdoors and dim interiors.
    pub fn update_exposure(&mut self, indoor_factor: f32, sun_int: f32, dt: f32) {
        let outdoor_target = (1.15 / (0.6 + sun_int * 0.22)).clamp(0.45, 1.35);
        let indoor_target = 1.65;
        let target = outdoor_target * (1.0 - indoor_factor) + indoor_target * indoor_factor;
        self.current_exposure += (target - self.current_exposure) * (dt * 2.5).min(1.0);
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
            ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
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
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bloom_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src_view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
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

fn create_bloom_mips(device: &wgpu::Device, w: u32, h: u32) -> Vec<(wgpu::Texture, wgpu::TextureView)> {
    (0..BLOOM_MIPS)
        .map(|i| {
            let mw = (w >> (i + 1)).max(1);
            let mh = (h >> (i + 1)).max(1);
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bloom_mip"),
                size: wgpu::Extent3d { width: mw, height: mh, depth_or_array_layers: 1 },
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
        })
        .collect()
}

fn create_ao_targets(
    device: &wgpu::Device,
    w: u32,
    h: u32,
) -> (wgpu::Texture, wgpu::TextureView, wgpu::Texture, wgpu::TextureView) {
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

fn create_targets(
    device: &wgpu::Device,
    w: u32,
    h: u32,
) -> (wgpu::Texture, wgpu::TextureView, wgpu::Texture, wgpu::TextureView) {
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
