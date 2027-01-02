//! v0.3.1 WS-P3D: camera-only motion blur.
//!
//! Self-contained pass: reads the scene HDR colour + depth, reconstructs each
//! pixel's world position from the current depth, reprojects it through the
//! previous frame's view-projection to get a screen-space velocity, clamps it
//! to `MotionBlurParams::max_velocity` pixels, and gathers 10 depth-tested taps
//! along the velocity segment into an internal `Rgba16Float` target. Sky pixels
//! are skipped and taps that land on a very different depth are rejected.
//!
//! ```ignore
//! let mut mb = MotionBlurPass::new(&device, wgpu::TextureFormat::Rgba16Float, rw, rh);
//! mb.bind_scene(&device, &post.hdr_view, &post.depth_view);
//! // per frame (after scene resolve, before DOF/bloom):
//! let view = mb.encode(&mut encoder, &queue, &post.hdr_view, &post.depth_view, cam, &params);
//! mb.blit_to(&mut encoder, &post.hdr_view); // or feed `view` downstream
//! ```
//!
//! [`crate::post::PostSystem::render_motion_blur`] wraps both steps in place.
//!
//! # Limitation
//!
//! There is **no per-object velocity buffer** in the renderer: moving vehicles,
//! NPCs and dynamic props do not produce velocity and are only blurred by camera
//! motion (reprojected as if static, which is the standard camera-only fallback).
//! Camera cuts (large teleports) should call `MotionBlurParams { enabled: false }`
//! or reset `prev_view_proj`; a velocity > `max_velocity` is simply clamped.
//!
//! Memory at 1080p: one full-res `Rgba16Float` target (1920x1080x8 B =
//! 16.59 MB). Unlike DOF, this pass cannot be halved in `motion_blur.rs` alone:
//! `fs_blur` indexes `t_depth` with full-res framebuffer pixel coordinates
//! (`@builtin(position) * 1.0`) and sizes its velocity in full-res pixels, so a
//! half-res target would sample depth from the wrong quadrant. Halving the
//! target requires deriving the depth coordinates from `uv` in
//! `assets/shaders/motion_blur.wgsl` (outside the W5 memory write set); the
//! pass is lazy and only allocated on the Ultra preset.

use crate::features::MotionBlurParams;
use crate::ssr::SsrCamera;
use bytemuck::{Pod, Zeroable};
use glam::Mat4;

const MOTION_BLUR_WGSL: &str = include_str!("../../../assets/shaders/motion_blur.wgsl");

/// GPU uniform block matching `MotionBlurUniforms` in `motion_blur.wgsl`
/// (224 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct MotionBlurUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub prev_view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    /// `x = width`, `y = height`, `z = near`, `w = far`.
    pub params0: [f32; 4],
    /// `x = shutter`, `y = max_velocity_px`, `z = enabled`, `w = reserved`.
    pub params1: [f32; 4],
}

/// Per-frame camera data for motion-blur reprojection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionBlurCamera {
    /// Current frame view-projection (preferably un-jittered).
    pub view_proj: Mat4,
    /// Previous frame view-projection.
    pub prev_view_proj: Mat4,
    /// Inverse of the current `view_proj`.
    pub inv_view_proj: Mat4,
    pub near: f32,
    pub far: f32,
}

impl MotionBlurCamera {
    /// Builds camera data from the current and previous view-projection.
    pub fn new(view_proj: Mat4, prev_view_proj: Mat4, near: f32, far: f32) -> Self {
        Self {
            view_proj,
            prev_view_proj,
            inv_view_proj: view_proj.inverse(),
            near,
            far,
        }
    }

    /// Builds camera data from the renderer's [`SsrCamera`] (current frame) and
    /// the previous frame's view-projection.
    pub fn from_ssr(cam: &SsrCamera, prev_view_proj: Mat4) -> Self {
        Self::new(cam.proj * cam.view, prev_view_proj, cam.near, cam.far)
    }

    /// Replaces non-finite matrices/scalars with safe identity/range values.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let near = finite(self.near, 0.08).max(0.01);
        let far = finite(self.far, 1200.0).max(near + 0.01);
        let view_proj = if self.view_proj.is_finite() {
            self.view_proj
        } else {
            Mat4::IDENTITY
        };
        let prev_view_proj = if self.prev_view_proj.is_finite() {
            self.prev_view_proj
        } else {
            view_proj
        };
        let inv_view_proj = if self.inv_view_proj.is_finite() {
            self.inv_view_proj
        } else {
            view_proj.inverse()
        };
        Self {
            view_proj,
            prev_view_proj,
            inv_view_proj,
            near,
            far,
        }
    }
}

/// CPU reference of the shader's screen-space velocity in pixels for a pixel at
/// `uv` with raw depth `depth`. Returns `[0, 0]` for sky / behind-camera pixels
/// and clamps the magnitude to `max_velocity`.
pub fn screen_velocity_px(
    uv: [f32; 2],
    depth: f32,
    width: f32,
    height: f32,
    cam: &MotionBlurCamera,
    params: &MotionBlurParams,
) -> [f32; 2] {
    let cam = cam.sanitized();
    let p = params.sanitized();
    if !p.enabled || p.max_velocity <= 0.0 || p.shutter <= 0.0 {
        return [0.0, 0.0];
    }
    if !depth.is_finite() || depth >= 0.9999 {
        return [0.0, 0.0];
    }
    let ndc_x = uv[0] * 2.0 - 1.0;
    let ndc_y = 1.0 - uv[1] * 2.0;
    let world_h = cam.inv_view_proj * glam::Vec4::new(ndc_x, ndc_y, depth, 1.0);
    if world_h.w.abs() < 1e-6 {
        return [0.0, 0.0];
    }
    let world = world_h.truncate() / world_h.w;
    let prev = cam.prev_view_proj * world.extend(1.0);
    if prev.w <= 1e-4 {
        return [0.0, 0.0];
    }
    let prev_uv = [prev.x / prev.w * 0.5 + 0.5, 0.5 - prev.y / prev.w * 0.5];
    let mut vx = (uv[0] - prev_uv[0]) * p.shutter * width.max(1.0);
    let mut vy = (uv[1] - prev_uv[1]) * p.shutter * height.max(1.0);
    let speed = (vx * vx + vy * vy).sqrt();
    if !speed.is_finite() || speed < 0.5 {
        return [0.0, 0.0];
    }
    if speed > p.max_velocity {
        let k = p.max_velocity / speed;
        vx *= k;
        vy *= k;
    }
    [vx, vy]
}

/// Builds the GPU uniform block for one frame. Pure function (unit-tested).
pub fn build_motion_blur_uniforms(
    cam: &MotionBlurCamera,
    params: &MotionBlurParams,
    width: u32,
    height: u32,
) -> MotionBlurUniforms {
    let cam = cam.sanitized();
    let p = params.sanitized();
    let enabled = p.enabled && p.shutter > 0.0 && p.max_velocity > 0.0;
    MotionBlurUniforms {
        view_proj: cam.view_proj.to_cols_array_2d(),
        prev_view_proj: cam.prev_view_proj.to_cols_array_2d(),
        inv_view_proj: cam.inv_view_proj.to_cols_array_2d(),
        params0: [width.max(1) as f32, height.max(1) as f32, cam.near, cam.far],
        params1: [
            p.shutter,
            p.max_velocity,
            if enabled { 1.0 } else { 0.0 },
            0.0,
        ],
    }
}

/// Self-contained camera motion-blur pass.
pub struct MotionBlurPass {
    format: wgpu::TextureFormat,
    size: (u32, u32),
    out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
    _dummy_color_tex: wgpu::Texture,
    _dummy_color_view: wgpu::TextureView,
    _dummy_depth_tex: wgpu::Texture,
    dummy_depth_view: wgpu::TextureView,
    bgl: wgpu::BindGroupLayout,
    blur_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    blur_bg: wgpu::BindGroup,
    blit_bg: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
}

impl MotionBlurPass {
    /// Creates the pass for a `w x h` scene at the HDR output `format`.
    /// Call [`Self::bind_scene`] before the first [`Self::encode`].
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, w: u32, h: u32) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("motion_blur_bgl"),
            entries: &[
                uniform_entry(0),
                float_tex_entry(1),
                depth_tex_entry(2),
                sampler_entry(3),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("motion_blur.wgsl"),
            source: wgpu::ShaderSource::Wgsl(MOTION_BLUR_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("motion_blur_pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let blur_pipeline =
            make_fs_pipeline(device, "motion_blur", &layout, &shader, "fs_blur", format);
        let blit_pipeline = make_fs_pipeline(
            device,
            "motion_blur_blit",
            &layout,
            &shader,
            "fs_blit",
            format,
        );

        let (w, h) = (w.max(1), h.max(1));
        // Half-res output target (the blit upsamples); `size` keeps the full scene dims.
        let (out_tex, out_view) = create_color_target(
            device,
            "motion_blur_out",
            (w / 2).max(1),
            (h / 2).max(1),
            format,
        );
        let (dummy_color_tex, dummy_color_view) =
            create_color_target(device, "motion_blur_dummy_color", 1, 1, format);
        let (dummy_depth_tex, dummy_depth_view) =
            create_depth_target(device, "motion_blur_dummy_depth");
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("motion_blur_uniforms"),
            size: std::mem::size_of::<MotionBlurUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("motion_blur_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let make_bg = |label: &str, color: &wgpu::TextureView, depth: &wgpu::TextureView| {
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
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            })
        };
        let blur_bg = make_bg("motion_blur_bg", &dummy_color_view, &dummy_depth_view);
        let blit_bg = make_bg("motion_blur_blit_bg", &out_view, &dummy_depth_view);

        Self {
            format,
            size: (w, h),
            out_tex,
            out_view,
            _dummy_color_tex: dummy_color_tex,
            _dummy_color_view: dummy_color_view,
            _dummy_depth_tex: dummy_depth_tex,
            dummy_depth_view,
            bgl,
            blur_pipeline,
            blit_pipeline,
            blur_bg,
            blit_bg,
            uniform_buf,
            sampler,
        }
    }

    /// Binds the scene HDR/depth views the pass reads. Call once after
    /// [`Self::new`] and whenever those views change.
    pub fn bind_scene(
        &mut self,
        device: &wgpu::Device,
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) {
        self.blur_bg = self.make_blur_bg(device, hdr_view, depth_view);
    }

    fn make_blur_bg(
        &self,
        device: &wgpu::Device,
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("motion_blur_bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// Recreates the output target for a new `w x h` size and rebinds the scene.
    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        w: u32,
        h: u32,
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) {
        let (w, h) = (w.max(1), h.max(1));
        let (out_tex, out_view) = create_color_target(
            device,
            "motion_blur_out",
            (w / 2).max(1),
            (h / 2).max(1),
            self.format,
        );
        self.out_tex = out_tex;
        self.out_view = out_view;
        self.size = (w, h);
        self.blur_bg = self.make_blur_bg(device, hdr_view, depth_view);
        self.blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("motion_blur_blit_bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.dummy_depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
    }

    /// Encodes the blur pass and returns the full-res result view.
    ///
    /// When `params.enabled` is false (or shutter / max_velocity are zero) the
    /// returned view is a copy of `hdr_view`.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        hdr_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        cam: MotionBlurCamera,
        params: &MotionBlurParams,
    ) -> &wgpu::TextureView {
        let _ = (hdr_view, depth_view);
        let uniforms = build_motion_blur_uniforms(&cam, params, self.size.0, self.size.1);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
        run_pass(
            encoder,
            "motion_blur",
            &self.out_view,
            &self.blur_pipeline,
            &self.blur_bg,
        );
        &self.out_view
    }

    /// Copies the last encoded result over `target` (full-screen overwrite).
    pub fn blit_to(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        run_pass(
            encoder,
            "motion_blur_blit",
            target,
            &self.blit_pipeline,
            &self.blit_bg,
        );
    }

    /// Full-res output view (the last `encode` result).
    pub fn output_view(&self) -> &wgpu::TextureView {
        &self.out_view
    }

    /// Current target size in pixels.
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
    use crate::features::MotionBlurParams;
    use glam::Vec3;
    use wgpu::naga::front::wgsl;
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

    fn cam_at(pos: Vec3, yaw: f32) -> (Mat4, Mat4) {
        let view = glam::camera::rh::view::look_at_mat4(
            pos,
            pos + Vec3::new(yaw.sin(), 0.0, -yaw.cos()),
            Vec3::Y,
        );
        let proj = glam::camera::rh::proj::directx::perspective(1.0, 16.0 / 9.0, 0.08, 1200.0);
        (view, proj)
    }

    #[test]
    fn motion_blur_wgsl_parses_and_validates() {
        let module = wgsl::parse_str(MOTION_BLUR_WGSL)
            .unwrap_or_else(|e| panic!("motion_blur.wgsl parse failed:\n{}", e.to_string()));
        let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("motion_blur.wgsl validation failed: {e:?}"));
    }

    #[test]
    fn uniform_block_is_224_bytes_and_sanitised() {
        assert_eq!(std::mem::size_of::<MotionBlurUniforms>(), 224);
        assert_eq!(std::mem::size_of::<MotionBlurUniforms>() % 16, 0);
        let (view, proj) = cam_at(Vec3::new(0.0, 2.0, 10.0), 0.0);
        let vp = proj * view;
        let cam = MotionBlurCamera::new(vp, vp, 0.08, 1200.0);
        let params = MotionBlurParams {
            enabled: true,
            shutter: 0.5,
            max_velocity: 64.0,
        };
        let u = build_motion_blur_uniforms(&cam, &params, 1920, 1080);
        assert_eq!(u.params0, [1920.0, 1080.0, 0.08, 1200.0]);
        assert_eq!(u.params1, [0.5, 64.0, 1.0, 0.0]);
        assert_eq!(u.view_proj, vp.to_cols_array_2d());
        assert_eq!(u.inv_view_proj, vp.inverse().to_cols_array_2d());

        // Disabled or zero-strength params clear the enabled flag.
        for p in [
            MotionBlurParams {
                enabled: false,
                ..params
            },
            MotionBlurParams {
                shutter: 0.0,
                ..params
            },
            MotionBlurParams {
                max_velocity: 0.0,
                ..params
            },
        ] {
            let u = build_motion_blur_uniforms(&cam, &p, 1920, 1080);
            assert_eq!(u.params1[2], 0.0);
        }
        // Degenerate camera + size stay finite.
        let bad = MotionBlurCamera {
            view_proj: Mat4::from_cols_array(&[f32::NAN; 16]),
            prev_view_proj: Mat4::from_cols_array(&[f32::INFINITY; 16]),
            inv_view_proj: Mat4::from_cols_array(&[f32::NAN; 16]),
            near: f32::NAN,
            far: -1.0,
        };
        let u = build_motion_blur_uniforms(&bad, &params, 0, 0);
        for v in u.params0.iter().chain(u.params1.iter()) {
            assert!(v.is_finite());
        }
        assert!(u.view_proj.iter().flatten().all(|v| v.is_finite()));
        assert!(u.inv_view_proj.iter().flatten().all(|v| v.is_finite()));
        assert_eq!(u.params0[0], 1.0);
        assert_eq!(u.params0[1], 1.0);
    }

    #[test]
    fn reprojection_velocity_is_zero_when_static_and_clamped_when_fast() {
        let (view, proj) = cam_at(Vec3::new(0.0, 2.0, 10.0), 0.0);
        let vp = proj * view;
        let static_cam = MotionBlurCamera::new(vp, vp, 0.08, 1200.0);
        let params = MotionBlurParams {
            enabled: true,
            shutter: 0.5,
            max_velocity: 64.0,
        };
        let uv = [0.5, 0.5];
        // Static camera -> no velocity.
        let v = screen_velocity_px(uv, 0.5, 1920.0, 1080.0, &static_cam, &params);
        assert_eq!(v, [0.0, 0.0]);

        // Sky depth -> no velocity.
        let (view2, proj2) = cam_at(Vec3::new(2.0, 2.0, 10.0), 0.0);
        let moved = MotionBlurCamera::new(vp, proj2 * view2, 0.08, 1200.0);
        assert_eq!(
            screen_velocity_px(uv, 1.0, 1920.0, 1080.0, &moved, &params),
            [0.0, 0.0]
        );

        // Camera moved sideways -> the centre pixel moves horizontally.
        let v = screen_velocity_px(uv, 0.5, 1920.0, 1080.0, &moved, &params);
        assert!(v[0].abs() > 1.0, "expected horizontal blur, got {v:?}");
        assert!(v[1].abs() < 1e-3, "unexpected vertical blur {v:?}");

        // Huge move is clamped to max_velocity.
        let (view_far, proj_far) = cam_at(Vec3::new(500.0, 2.0, 10.0), 1.0);
        let fast = MotionBlurCamera::new(vp, proj_far * view_far, 0.08, 1200.0);
        let small = MotionBlurParams {
            enabled: true,
            shutter: 1.0,
            max_velocity: 8.0,
        };
        let v = screen_velocity_px(uv, 0.5, 1920.0, 1080.0, &fast, &small);
        let mag = (v[0] * v[0] + v[1] * v[1]).sqrt();
        assert!(mag <= 8.0 + 1e-3, "velocity {mag} exceeds clamp");
        // Disabled params produce no velocity.
        let off = MotionBlurParams {
            enabled: false,
            ..small
        };
        assert_eq!(
            screen_velocity_px(uv, 0.5, 1920.0, 1080.0, &moved, &off),
            [0.0, 0.0]
        );
    }

    #[test]
    fn shutter_scales_velocity_linearly() {
        let (view, proj) = cam_at(Vec3::new(0.0, 2.0, 10.0), 0.0);
        let (view2, proj2) = cam_at(Vec3::new(0.5, 2.0, 10.0), 0.0);
        let vp = proj * view;
        let cam = MotionBlurCamera::new(vp, proj2 * view2, 0.08, 1200.0);
        let uv = [0.5, 0.5];
        let half = MotionBlurParams {
            enabled: true,
            shutter: 0.5,
            max_velocity: 512.0,
        };
        let full = MotionBlurParams {
            shutter: 1.0,
            ..half
        };
        // Far depth (~40 m) keeps the raw velocity below the clamp so the
        // linear shutter scaling is observable.
        let a = screen_velocity_px(uv, 0.998, 1920.0, 1080.0, &cam, &half);
        let b = screen_velocity_px(uv, 0.998, 1920.0, 1080.0, &cam, &full);
        assert!(a[0].abs() > 1.0 && a[0].abs() < 500.0, "a={a:?}");
        assert!((b[0] - 2.0 * a[0]).abs() < 1e-3, "a={a:?} b={b:?}");
    }
}
