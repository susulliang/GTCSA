//! v0.3.1 WS-P3D: depth of field (half-res CoC + golden-angle bokeh gather).
//!
//! Self-contained pass: reads the scene HDR colour + depth, writes a half-res
//! blurred copy into its own `Rgba16Float` target and returns that view; the
//! existing `blit_to` pass upsamples it back to full res with the linear
//! sampler.
//!
//! ```ignore
//! let mut dof = DofPass::new(&device, wgpu::TextureFormat::Rgba16Float, rw, rh);
//! dof.bind_scene(&device, &post.hdr_view, &post.depth_view);
//! // per frame (after TAA resolve / reflections, before bloom):
//! let view = dof.encode(&mut encoder, &queue, &post.hdr_view, &post.depth_view, cam, &params);
//! // either feed `view` to the composite, or write it back in place:
//! dof.blit_to(&mut encoder, &post.hdr_view);
//! ```
//!
//! For integrator convenience [`crate::post::PostSystem::render_dof`] wraps both
//! steps and applies the result in place to `post.hdr_view`.
//!
//! * **CoC** is computed at half resolution from linear depth: a focus band
//!   `focus_dist +/- focus_range` is exactly sharp, near field is signed
//!   negative, far field positive, magnitude
//!   `1 - exp(-max(|d - focus| - range, 0) * aperture * K / max(d, 1))` scaled
//!   to `max_coc` pixels (full-res pixels). `K = 0.35`.
//! * **Bokeh gather** runs at half resolution with 16 golden-angle taps inside
//!   the centre pixel's CoC disc, each tap weighted by its own CoC coverage and
//!   depth-tested so sharp foreground silhouettes do not dissolve into a blurred
//!   background.
//! * **Composite** runs at half resolution and blends the sharp colour
//!   (bilinearly sampled from the full-res HDR scene) with the bokeh by the
//!   CoC (tiny CoCs stay sharp); `blit_to` then upsamples the half-res result
//!   over the full-res HDR scene.
//!
//! Gameplay defaults (large `focus_range`, `max_coc = 4`) only soften the far
//! skyline; capture/cinematic mode can pass a shallow `focus_range` and large
//! `max_coc` for hero shots.
//!
//! Memory at 1080p (v0.3.1 memory audit): half-res CoC 960x540 RGBA16F
//! (4.15 MB) + half-res bokeh 960x540 RGBA16F (4.15 MB) + half-res output
//! 960x540 RGBA16F (4.15 MB) = ~12.44 MB (was ~24.89 MB with a full-res
//! 1920x1080 RGBA16F output).

use crate::features::DofParams;
use crate::ssr::SsrCamera;
use bytemuck::{Pod, Zeroable};
use glam::Mat4;

const DOF_WGSL: &str = include_str!("../../../assets/shaders/dof.wgsl");

/// CoC scale constant shared by the shader (`params2.w`) and [`coc_pixels`].
pub const DOF_COC_K: f32 = 0.35;

/// GPU uniform block matching `DofUniforms` in `dof.wgsl` (112 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct DofUniforms {
    pub inv_view_proj: [[f32; 4]; 4],
    /// `x = full width`, `y = full height`, `z = near`, `w = far`.
    pub params0: [f32; 4],
    /// `x = focus_dist`, `y = focus_range`, `z = aperture`, `w = max_coc_px`.
    pub params1: [f32; 4],
    /// `x = half width`, `y = half height`, `z = enabled`, `w = coc_k`.
    pub params2: [f32; 4],
}

/// Per-frame camera data for the DOF pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DofCamera {
    pub inv_view_proj: Mat4,
    pub near: f32,
    pub far: f32,
    /// Manual focus distance in metres. `<= 0` falls back to `DofParams::focus_dist`.
    pub focus_distance: f32,
}

impl DofCamera {
    /// Builds camera data from an already-inverted view-projection matrix.
    pub fn new(inv_view_proj: Mat4, near: f32, far: f32, focus_distance: f32) -> Self {
        Self {
            inv_view_proj,
            near,
            far,
            focus_distance,
        }
    }

    /// Builds camera data from the current view-projection matrix.
    pub fn from_view_proj(view_proj: Mat4, near: f32, far: f32, focus_distance: f32) -> Self {
        Self::new(view_proj.inverse(), near, far, focus_distance)
    }

    /// Builds camera data from the renderer's [`SsrCamera`] (shared by SSR,
    /// decals, TAA and the post passes) plus a focus distance.
    pub fn from_ssr(cam: &SsrCamera, focus_distance: f32) -> Self {
        Self::new(
            cam.inv_view * cam.inv_proj,
            cam.near,
            cam.far,
            focus_distance,
        )
    }

    /// Replaces non-finite values with safe defaults.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let near = finite(self.near, 0.08).max(0.01);
        let far = finite(self.far, 1200.0).max(near + 0.01);
        let inv = if self.inv_view_proj.is_finite() {
            self.inv_view_proj
        } else {
            Mat4::IDENTITY
        };
        Self {
            inv_view_proj: inv,
            near,
            far,
            focus_distance: finite(self.focus_distance, 0.0),
        }
    }
}

/// CPU reference of the shader's signed CoC in normalised units (-1..1).
/// Negative = near field (closer than focus), positive = far field.
pub fn signed_coc(dist: f32, focus_dist: f32, focus_range: f32, aperture: f32) -> f32 {
    let focus = if focus_dist.is_finite() {
        focus_dist.max(0.1)
    } else {
        20.0
    };
    let range = if focus_range.is_finite() {
        focus_range.max(0.0)
    } else {
        10.0
    };
    let ap = if aperture.is_finite() {
        aperture.max(0.5)
    } else {
        2.8
    };
    if dist.is_nan() {
        return 0.0;
    }
    // Far-field saturation limit: 1 - exp(-aperture * K).
    let sat = 1.0 - (-(ap * DOF_COC_K)).exp();
    if !dist.is_finite() {
        return if dist > 0.0 { sat } else { -sat };
    }
    let d = dist.max(0.05);
    let excess = (d - focus).abs() - range;
    if excess <= 0.0 {
        return 0.0;
    }
    let e = excess * ap * DOF_COC_K / d.max(1.0);
    let mag = 1.0 - (-e).exp();
    if d < focus { -mag } else { mag }
}

/// CPU reference of the signed CoC in full-res pixels.
pub fn coc_pixels(dist: f32, params: &DofParams) -> f32 {
    let p = params.sanitized();
    signed_coc(dist, p.focus_dist, p.focus_range, p.aperture) * p.max_coc
}

/// Builds the uniform block for one frame. Pure function (unit-tested).
pub fn build_dof_uniforms(
    cam: &DofCamera,
    params: &DofParams,
    width: u32,
    height: u32,
) -> DofUniforms {
    let cam = cam.sanitized();
    let p = params.sanitized();
    let focus = if cam.focus_distance.is_finite() && cam.focus_distance > 0.0 {
        cam.focus_distance.clamp(0.1, 2000.0)
    } else {
        p.focus_dist
    };
    let w = width.max(1);
    let h = height.max(1);
    let enabled = p.enabled && p.max_coc > 0.0;
    DofUniforms {
        inv_view_proj: cam.inv_view_proj.to_cols_array_2d(),
        params0: [w as f32, h as f32, cam.near, cam.far],
        params1: [focus, p.focus_range, p.aperture, p.max_coc],
        params2: [
            (w / 2).max(1) as f32,
            (h / 2).max(1) as f32,
            if enabled { 1.0 } else { 0.0 },
            DOF_COC_K,
        ],
    }
}

/// Self-contained DOF pass: half-res CoC, half-res bokeh gather, half-res
/// composite, plus an in-place blit helper that upsamples to full res.
pub struct DofPass {
    format: wgpu::TextureFormat,
    size: (u32, u32),
    out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
    coc_tex: wgpu::Texture,
    coc_view: wgpu::TextureView,
    gather_tex: wgpu::Texture,
    gather_view: wgpu::TextureView,
    _dummy_color_tex: wgpu::Texture,
    dummy_color_view: wgpu::TextureView,
    _dummy_depth_tex: wgpu::Texture,
    dummy_depth_view: wgpu::TextureView,
    bgl: wgpu::BindGroupLayout,
    coc_pipeline: wgpu::RenderPipeline,
    gather_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    coc_bg: wgpu::BindGroup,
    gather_bg: wgpu::BindGroup,
    composite_bg: wgpu::BindGroup,
    blit_bg: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
}

impl DofPass {
    /// Creates the pass for a `w x h` scene at the HDR output `format`
    /// (`wgpu::TextureFormat::Rgba16Float` in the engine).
    ///
    /// Call [`Self::bind_scene`] with the scene HDR/depth views before the first
    /// [`Self::encode`] (the constructor binds 1x1 placeholders).
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, w: u32, h: u32) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dof_bgl"),
            entries: &[
                uniform_entry(0),
                float_tex_entry(1),
                depth_tex_entry(2),
                float_tex_entry(3),
                float_tex_entry(4),
                sampler_entry(5),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dof.wgsl"),
            source: wgpu::ShaderSource::Wgsl(DOF_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dof_pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let coc_pipeline = make_fs_pipeline(device, "dof_coc", &layout, &shader, "fs_coc", format);
        let gather_pipeline =
            make_fs_pipeline(device, "dof_gather", &layout, &shader, "fs_gather", format);
        let composite_pipeline = make_fs_pipeline(
            device,
            "dof_composite",
            &layout,
            &shader,
            "fs_composite",
            format,
        );
        let blit_pipeline =
            make_fs_pipeline(device, "dof_blit", &layout, &shader, "fs_blit", format);

        let (w, h) = (w.max(1), h.max(1));
        let (coc_tex, coc_view) =
            create_color_target(device, "dof_coc", (w / 2).max(1), (h / 2).max(1), format);
        let (gather_tex, gather_view) =
            create_color_target(device, "dof_gather", (w / 2).max(1), (h / 2).max(1), format);
        // F: the composite result is half-res; `blit_to` upsamples it with the
        // linear sampler instead of holding a full-res RGBA16F target.
        let (out_tex, out_view) =
            create_color_target(device, "dof_out", (w / 2).max(1), (h / 2).max(1), format);
        let (dummy_color_tex, dummy_color_view) =
            create_color_target(device, "dof_dummy_color", 1, 1, format);
        let (dummy_depth_tex, dummy_depth_view) = create_depth_target(device, "dof_dummy_depth");
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dof_uniforms"),
            size: std::mem::size_of::<DofUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("dof_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let make_bg = |label: &str,
                       color: &wgpu::TextureView,
                       depth: &wgpu::TextureView,
                       coc: &wgpu::TextureView,
                       gather: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(coc),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(gather),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            })
        };
        let coc_bg = make_bg(
            "dof_coc_bg",
            &dummy_color_view,
            &dummy_depth_view,
            &dummy_color_view,
            &dummy_color_view,
        );
        let gather_bg = make_bg(
            "dof_gather_bg",
            &dummy_color_view,
            &dummy_depth_view,
            &coc_view,
            &dummy_color_view,
        );
        let composite_bg = make_bg(
            "dof_composite_bg",
            &dummy_color_view,
            &dummy_depth_view,
            &coc_view,
            &gather_view,
        );
        let blit_bg = make_bg(
            "dof_blit_bg",
            &out_view,
            &dummy_depth_view,
            &dummy_color_view,
            &dummy_color_view,
        );

        Self {
            format,
            size: (w, h),
            out_tex,
            out_view,
            coc_tex,
            coc_view,
            gather_tex,
            gather_view,
            _dummy_color_tex: dummy_color_tex,
            dummy_color_view,
            _dummy_depth_tex: dummy_depth_tex,
            dummy_depth_view,
            bgl,
            coc_pipeline,
            gather_pipeline,
            composite_pipeline,
            blit_pipeline,
            coc_bg,
            gather_bg,
            composite_bg,
            blit_bg,
            uniform_buf,
            sampler,
        }
    }

    /// Binds the scene HDR/depth views the pass reads. Call once after
    /// [`Self::new`] and again whenever those views change (e.g. after a resize
    /// or target reallocation).
    pub fn bind_scene(
        &mut self,
        device: &wgpu::Device,
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) {
        self.rebuild_bind_groups(device, hdr_view, depth_view);
    }

    /// Recreates targets for a new `w x h` size and rebinds the scene views.
    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        w: u32,
        h: u32,
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) {
        let (w, h) = (w.max(1), h.max(1));
        let (coc_tex, coc_view) = create_color_target(
            device,
            "dof_coc",
            (w / 2).max(1),
            (h / 2).max(1),
            self.format,
        );
        let (gather_tex, gather_view) = create_color_target(
            device,
            "dof_gather",
            (w / 2).max(1),
            (h / 2).max(1),
            self.format,
        );
        let (out_tex, out_view) = create_color_target(
            device,
            "dof_out",
            (w / 2).max(1),
            (h / 2).max(1),
            self.format,
        );
        self.coc_tex = coc_tex;
        self.coc_view = coc_view;
        self.gather_tex = gather_tex;
        self.gather_view = gather_view;
        self.out_tex = out_tex;
        self.out_view = out_view;
        self.size = (w, h);
        self.rebuild_bind_groups(device, hdr_view, depth_view);
    }

    fn rebuild_bind_groups(
        &mut self,
        device: &wgpu::Device,
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) {
        let make = |label: &str,
                    color: &wgpu::TextureView,
                    depth: &wgpu::TextureView,
                    coc: &wgpu::TextureView,
                    gather: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(coc),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(gather),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };
        self.coc_bg = make(
            "dof_coc_bg",
            &self.dummy_color_view,
            depth_view,
            &self.dummy_color_view,
            &self.dummy_color_view,
        );
        self.gather_bg = make(
            "dof_gather_bg",
            hdr_view,
            &self.dummy_depth_view,
            &self.coc_view,
            &self.dummy_color_view,
        );
        self.composite_bg = make(
            "dof_composite_bg",
            hdr_view,
            &self.dummy_depth_view,
            &self.coc_view,
            &self.gather_view,
        );
        self.blit_bg = make(
            "dof_blit_bg",
            &self.out_view,
            &self.dummy_depth_view,
            &self.dummy_color_view,
            &self.dummy_color_view,
        );
    }

    /// Encodes CoC + bokeh gather + composite and returns the half-res result.
    ///
    /// `hdr_view` / `depth_view` must be the same views passed to [`Self::new`]
    /// or the last [`Self::resize`]. When `params.enabled` is false or
    /// `max_coc == 0` the returned view is a copy of `hdr_view`. Call
    /// [`Self::blit_to`] to write the (bilinearly upsampled) result over a
    /// full-res target such as `post.hdr_view`.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        cam: DofCamera,
        params: &DofParams,
    ) -> &wgpu::TextureView {
        let _ = (hdr_view, depth_view);
        let p = params.sanitized();
        let uniforms = build_dof_uniforms(&cam, &p, self.size.0, self.size.1);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
        let enabled = p.enabled && p.max_coc > 0.0;
        if enabled {
            run_pass(
                encoder,
                "dof_coc",
                &self.coc_view,
                &self.coc_pipeline,
                &self.coc_bg,
            );
            run_pass(
                encoder,
                "dof_gather",
                &self.gather_view,
                &self.gather_pipeline,
                &self.gather_bg,
            );
        }
        run_pass(
            encoder,
            "dof_composite",
            &self.out_view,
            &self.composite_pipeline,
            &self.composite_bg,
        );
        &self.out_view
    }

    /// Copies the last encoded result over `target` (full-screen overwrite),
    /// so the pass can be applied in place to `post.hdr_view`.
    pub fn blit_to(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        run_pass(
            encoder,
            "dof_blit",
            target,
            &self.blit_pipeline,
            &self.blit_bg,
        );
    }

    /// Output view (the last `encode` result; half resolution).
    pub fn output_view(&self) -> &wgpu::TextureView {
        &self.out_view
    }

    /// Current target size in full-res pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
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

fn float_tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

fn depth_tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn create_color_target(
    device: &wgpu::Device,
    label: &'static str,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_depth_target(
    device: &wgpu::Device,
    label: &'static str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn make_fs_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    format: wgpu::TextureFormat,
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
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn run_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bg: &wgpu::BindGroup,
) {
    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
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
    rpass.set_pipeline(pipeline);
    rpass.set_bind_group(0, bg, &[]);
    rpass.draw(0..3, 0..1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::DofParams;
    use wgpu::naga::front::wgsl;
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

    fn test_cam(focus: f32) -> DofCamera {
        let view = glam::camera::rh::view::look_at_mat4(
            glam::Vec3::new(0.0, 2.0, 10.0),
            glam::Vec3::ZERO,
            glam::Vec3::Y,
        );
        let proj = glam::camera::rh::proj::directx::perspective(1.0, 16.0 / 9.0, 0.08, 1200.0);
        DofCamera::from_view_proj(proj * view, 0.08, 1200.0, focus)
    }

    #[test]
    fn dof_wgsl_parses_and_validates() {
        let module = wgsl::parse_str(DOF_WGSL)
            .unwrap_or_else(|e| panic!("dof.wgsl parse failed:\n{}", e.to_string()));
        let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("dof.wgsl validation failed: {e:?}"));
    }

    #[test]
    fn uniform_block_is_112_bytes_and_sanitised() {
        assert_eq!(std::mem::size_of::<DofUniforms>(), 112);
        assert_eq!(std::mem::size_of::<DofUniforms>() % 16, 0);
        let params = DofParams {
            enabled: true,
            focus_dist: 12.0,
            focus_range: 4.0,
            aperture: 2.8,
            max_coc: 6.0,
        };
        let u = build_dof_uniforms(&test_cam(0.0), &params, 1920, 1080);
        assert_eq!(u.params0, [1920.0, 1080.0, 0.08, 1200.0]);
        // focus_distance <= 0 falls back to params.focus_dist.
        assert_eq!(u.params1, [12.0, 4.0, 2.8, 6.0]);
        assert_eq!(u.params2, [960.0, 540.0, 1.0, DOF_COC_K]);
        // Camera focus_distance overrides the params value.
        let u2 = build_dof_uniforms(&test_cam(3.0), &params, 1920, 1080);
        assert_eq!(u2.params1[0], 3.0);
        // Disabled / zero max_coc clears the enabled flag.
        let off = DofParams {
            enabled: false,
            ..params
        };
        assert_eq!(
            build_dof_uniforms(&test_cam(0.0), &off, 1920, 1080).params2[2],
            0.0
        );
        let zero = DofParams {
            max_coc: 0.0,
            ..params
        };
        assert_eq!(
            build_dof_uniforms(&test_cam(0.0), &zero, 1920, 1080).params2[2],
            0.0
        );
        // Tiny / degenerate sizes never divide by zero.
        let u3 = build_dof_uniforms(&test_cam(0.0), &params, 0, 0);
        assert_eq!(u3.params0[0], 1.0);
        assert_eq!(u3.params2[0], 1.0);
    }

    #[test]
    fn camera_and_param_sanitisation_rejects_non_finite() {
        let bad = DofCamera {
            inv_view_proj: Mat4::from_cols_array(&[f32::NAN; 16]),
            near: f32::NAN,
            far: -5.0,
            focus_distance: f32::INFINITY,
        }
        .sanitized();
        assert!(bad.inv_view_proj.is_finite());
        assert_eq!(bad.near, 0.08);
        assert!(bad.far > bad.near);
        assert_eq!(bad.focus_distance, 0.0);

        let wild = DofParams {
            enabled: true,
            focus_dist: -1.0,
            focus_range: f32::NAN,
            aperture: 0.0,
            max_coc: 1000.0,
        }
        .sanitized();
        assert_eq!(wild.focus_dist, 0.1);
        assert_eq!(wild.focus_range, 10.0);
        assert_eq!(wild.aperture, 0.5);
        assert_eq!(wild.max_coc, 32.0);

        let u = build_dof_uniforms(&bad, &wild, 100, 100);
        for v in u
            .params0
            .iter()
            .chain(u.params1.iter())
            .chain(u.params2.iter())
        {
            assert!(v.is_finite(), "non-finite uniform value");
        }
    }

    #[test]
    fn coc_is_zero_in_focus_band_and_signed_outside() {
        let params = DofParams {
            enabled: true,
            focus_dist: 20.0,
            focus_range: 10.0,
            aperture: 2.8,
            max_coc: 4.0,
        };
        // Inside the focus band [10, 30] m: exactly sharp.
        for d in [10.0f32, 15.0, 20.0, 25.0, 30.0] {
            assert_eq!(coc_pixels(d, &params), 0.0, "d={d}");
        }
        // Near field is negative, far field positive.
        let near = coc_pixels(2.0, &params);
        let far = coc_pixels(200.0, &params);
        assert!(near < 0.0 && near >= -4.0, "near {near}");
        assert!(far > 0.0 && far <= 4.0, "far {far}");
        // Gameplay far-field softening on the skyline is subtle (<= ~2.5 px).
        assert!(far.abs() <= 2.6, "skyline coc {far} too strong");
        // Far CoC grows monotonically and saturates at max_coc.
        let a = coc_pixels(60.0, &params);
        let b = coc_pixels(120.0, &params);
        assert!(b > a && a > 0.0);
        let huge = coc_pixels(1.0e6, &params);
        assert!(huge > b && huge <= 4.0);

        // Shallow capture setup: strong blur at 10 m, sharp at focus.
        let shallow = DofParams {
            enabled: true,
            focus_dist: 3.0,
            focus_range: 0.3,
            aperture: 1.4,
            max_coc: 12.0,
        };
        assert_eq!(coc_pixels(3.0, &shallow), 0.0);
        assert!(coc_pixels(10.0, &shallow) > 2.0);
        assert!(coc_pixels(1.0, &shallow) < -2.0);
    }

    #[test]
    fn coc_reference_stays_finite_for_degenerate_inputs() {
        let params = DofParams {
            enabled: true,
            focus_dist: f32::NAN,
            focus_range: f32::NAN,
            aperture: f32::NAN,
            max_coc: f32::NAN,
        };
        for d in [0.0f32, 0.05, 1.0, 1000.0, f32::NAN, f32::INFINITY] {
            let c = coc_pixels(d, &params);
            assert!(c.is_finite(), "d={d} -> {c}");
        }
    }
}
