use crate::context::RenderContext;

const BLOOM_MIPS: usize = 5;
/// Anamorphic streak buffer is sourced from bloom mip 2 (1/8 res) and blurred horizontally.
const STREAK_MIP: usize = 2;

/// HDR color/depth targets, 5-mip Dual-Kawase Bloom + anamorphic streak,
/// Half-Res GTAO + Contact Shadows, then a two-stage output chain:
/// `composite` (HDR -> tonemapped display-referred LDR) and
/// `grade` (FXAA + RCAS + colour grade + grain + vignette -> swapchain).
///
/// Splitting the old single mega-shader means tonemapping runs once per pixel instead
/// of once per FXAA/RCAS tap (the old path re-sampled HDR, AO, bloom and volumetrics
/// up to 13 times per pixel).
pub struct PostSystem {
    pub hdr_tex: wgpu::Texture,
    pub hdr_view: wgpu::TextureView,
    pub depth_tex: wgpu::Texture,
    pub depth_view: wgpu::TextureView,
    pub ldr_tex: wgpu::Texture,
    pub ldr_view: wgpu::TextureView,
    pub streak_tex: wgpu::Texture,
    pub streak_view: wgpu::TextureView,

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

    pub composite_pipeline: wgpu::RenderPipeline,
    pub composite_bgl: wgpu::BindGroupLayout,
    pub composite_bg: Option<wgpu::BindGroup>,
    pub grade_pipeline: wgpu::RenderPipeline,
    pub grade_bgl: wgpu::BindGroupLayout,
    pub grade_bg: Option<wgpu::BindGroup>,

    pub current_exposure: f32,
    pub exposure_initialized: bool,
    pub fxaa_enabled: bool,
    pub grade_enabled: bool,
    pub grain_strength: f32,
    pub streak_strength: f32,
}

impl PostSystem {
    pub fn new(
        ctx: &RenderContext,
        frame_buf: &wgpu::Buffer,
        vol_view: &wgpu::TextureView,
        linear_sampler: &wgpu::Sampler,
    ) -> Self {
        let (hdr_tex, hdr_view, depth_tex, depth_view) =
            create_targets(&ctx.device, ctx.size.0, ctx.size.1);
        let bloom_mips = create_bloom_mips(&ctx.device, ctx.size.0, ctx.size.1);
        let (ao_raw_tex, ao_raw_view, ao_blur_tex, ao_blur_view) =
            create_ao_targets(&ctx.device, ctx.size.0, ctx.size.1);
        let (ldr_tex, ldr_view) = create_ldr_target(&ctx.device, ctx.size.0, ctx.size.1);
        let (streak_tex, streak_view) = create_streak_target(&ctx.device, ctx.size.0, ctx.size.1);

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
            composite_pipeline,
            composite_bgl,
            composite_bg: None,
            grade_pipeline,
            grade_bgl,
            grade_bg: None,
            current_exposure: 1.0,
            exposure_initialized: false,
            fxaa_enabled: true,
            grade_enabled: true,
            grain_strength: 0.012,
            streak_strength: 0.12,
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
        let (lt, lv) = create_ldr_target(device, w, h);
        self.ldr_tex = lt;
        self.ldr_view = lv;
        let (st, sv) = create_streak_target(device, w, h);
        self.streak_tex = st;
        self.streak_view = sv;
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
        self.bloom_down_bgs.push(make_bloom_bg(
            device,
            &self.bloom_bgl,
            &self.hdr_view,
            linear_sampler,
        ));
        for i in 0..(BLOOM_MIPS - 1) {
            self.bloom_down_bgs.push(make_bloom_bg(
                device,
                &self.bloom_bgl,
                &self.bloom_mips[i].1,
                linear_sampler,
            ));
        }
        self.bloom_up_bgs.clear();
        for i in 1..BLOOM_MIPS {
            self.bloom_up_bgs.push(make_bloom_bg(
                device,
                &self.bloom_bgl,
                &self.bloom_mips[i].1,
                linear_sampler,
            ));
        }
        self.streak_bg = Some(make_bloom_bg(
            device,
            &self.bloom_bgl,
            &self.bloom_mips[STREAK_MIP].1,
            linear_sampler,
        ));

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
                    resource: wgpu::BindingResource::TextureView(&self.ao_blur_view),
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

    /// Runs Half-Res GTAO + Contact Shadows, Bilateral Blur, 5-Mip Dual-Kawase HDR Bloom
    /// and the anamorphic streak generated from the resolved bloom chain.
    pub fn render_pre_passes(&self, encoder: &mut wgpu::CommandEncoder) {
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
        // Bloom Downsample (mip 0 uses Karis + soft threshold)
        run_fs_pass(
            encoder,
            "bloom_karis",
            &self.bloom_mips[0].1,
            &self.bloom_karis_pipeline,
            &self.bloom_down_bgs[0],
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        for i in 1..BLOOM_MIPS {
            run_fs_pass(
                encoder,
                "bloom_down",
                &self.bloom_mips[i].1,
                &self.bloom_down_pipeline,
                &self.bloom_down_bgs[i],
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
        }
        // Bloom Upsample (additive tent filter from mip 4 -> mip 0)
        for i in (0..(BLOOM_MIPS - 1)).rev() {
            run_fs_pass(
                encoder,
                "bloom_up",
                &self.bloom_mips[i].1,
                &self.bloom_up_pipeline,
                &self.bloom_up_bgs[i],
                wgpu::LoadOp::Load,
            );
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
    pub fn update_exposure(&mut self, indoor_factor: f32, sun_int: f32, dt: f32) {
        let outdoor_target = (1.15 / (0.6 + sun_int * 0.22)).clamp(0.45, 1.35);
        let indoor_target = 1.65;
        let target = outdoor_target * (1.0 - indoor_factor) + indoor_target * indoor_factor;
        if !self.exposure_initialized {
            self.current_exposure = target;
            self.exposure_initialized = true;
            return;
        }
        let rate = if target < self.current_exposure {
            3.4
        } else {
            2.1
        };
        self.current_exposure += (target - self.current_exposure) * (dt * rate).min(1.0);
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
) -> Vec<(wgpu::Texture, wgpu::TextureView)> {
    (0..BLOOM_MIPS)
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
