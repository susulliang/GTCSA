//! v0.3.1 WS-P1B: temporal anti-aliasing pass.
//!
//! Self-contained TAA resolve module delivered for the Wave-2 integrator (`I2`):
//!
//! * [`TaaPass::jitter_offset`] / [`TaaPass::jitter_projection`] produce the
//!   per-frame Halton(2, 3) sub-pixel projection jitter (in texel units).
//! * [`TaaPass::resolve`] reprojects the previous history with camera-only
//!   reprojection (no velocity buffer exists in this renderer), clips the
//!   history to a 3x3 variance-clipped YCoCg neighbourhood box, rejects
//!   disoccluded / out-of-frame / invalid-depth pixels to the current frame,
//!   blends with [`TaaParams::blend`] and ping-pongs the RGBA16F history target.
//! * [`TaaPass::reset_history`] discards the history after a camera teleport or
//!   cut; the next resolve then returns the current frame verbatim.
//!
//! ## API contract for `I2`
//!
//! ```text
//! let taa = TaaPass::new(&ctx.device, wgpu::TextureFormat::Rgba16Float, rw, rh);
//! // each frame:
//! let (jx, jy) = TaaPass::jitter_offset(frame_index);
//! let jittered_proj = TaaPass::jitter_projection(cam.proj, frame_index, rw as f32, rh as f32);
//! // render scene with `jittered_proj` into post.hdr_view + post.depth_view
//! let resolved = taa.resolve(&ctx.device, &ctx.queue, &mut encoder,
//!     &post.hdr_view, &post.depth_view, &taa_cam, &TaaParams {
//!         enabled: true, blend: quality.taa_blend, sharpen: 0.0,
//!     });
//! // sample `resolved` instead of `post.hdr_view` in bloom/composite, then
//! // copy the result into `post.hdr_view` or feed the composite bind group.
//! ```
//!
//! `TaaParams::blend` is the **current-frame weight**: `0.1` keeps 90 % history
//! (stable, slower to react), higher values are more responsive and less stable.
//! This matches the frozen Wave-0 documentation in `quality.rs`.

use crate::features::TaaParams;
use bytemuck::{Pod, Zeroable};
use glam::Mat4;

const COMMON_WGSL: &str = include_str!("../../../assets/shaders/common.wgsl");
const TAA_WGSL: &str = include_str!("../../../assets/shaders/taa.wgsl");

/// GPU uniform block for the resolve shader. Column-major `mat4x4<f32>` layout
/// matching `TaaUniforms` in `assets/shaders/taa.wgsl` (160 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct TaaUniforms {
    pub prev_view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    /// `x = blend`, `y = sharpen`, `z = history_valid`, `w = reserved`.
    pub params: [f32; 4],
    /// `x = width`, `y = height`, `z = near`, `w = far`.
    pub params2: [f32; 4],
}

/// Per-frame camera data for TAA reprojection.
///
/// The caller supplies both the current and the previous frame's view-projection
/// (the pass does not track cameras itself, so it stays usable with any camera
/// source). [`TaaCamera::new`] derives `inv_view_proj` from `view_proj`; use
/// [`TaaCamera::from_view_proj`] when starting from separate view/projection
/// matrices. `view_proj` is kept for callers that store the current matrix and
/// hand it back as `prev_view_proj` on the next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaaCamera {
    pub view_proj: Mat4,
    pub prev_view_proj: Mat4,
    pub inv_view_proj: Mat4,
    pub near: f32,
    pub far: f32,
}

impl TaaCamera {
    /// Builds camera data from the current view-projection (already including
    /// any TAA jitter), the previous frame's view-projection (un-jittered or
    /// jittered — the difference is sub-pixel) and the near/far planes.
    pub fn new(view_proj: Mat4, prev_view_proj: Mat4, near: f32, far: f32) -> Self {
        Self {
            view_proj,
            prev_view_proj,
            inv_view_proj: view_proj.inverse(),
            near,
            far,
        }
    }

    /// Convenience constructor from separate view and projection matrices;
    /// `view_proj` is computed as `proj * view`.
    pub fn from_view_proj(
        view: Mat4,
        proj: Mat4,
        prev_view_proj: Mat4,
        near: f32,
        far: f32,
    ) -> Self {
        Self::new(proj * view, prev_view_proj, near, far)
    }
}

/// Halton radical inverse of `index` in `base`, in `[0, 1)`.
fn radical_inverse(mut index: u32, base: u32) -> f32 {
    let inv_base = 1.0 / base as f32;
    let mut factor = inv_base;
    let mut result = 0.0;
    while index > 0 {
        result += (index % base) as f32 * factor;
        index /= base;
        factor *= inv_base;
    }
    result
}

/// Pure history ping-pong / validity bookkeeping, kept device-free so it can be
/// unit-tested without a GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HistoryState {
    width: u32,
    height: u32,
    write_index: usize,
    valid: bool,
}

impl HistoryState {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            write_index: 0,
            valid: false,
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.reset();
    }

    fn reset(&mut self) {
        self.write_index = 0;
        self.valid = false;
    }

    /// Index of the history target written this frame.
    fn write_target(&self) -> usize {
        self.write_index
    }

    /// Index of the previous frame's resolved history (read this frame).
    fn read_target(&self) -> usize {
        self.write_index ^ 1
    }

    /// Marks the frame written and flips the ping-pong; returns the index that
    /// was just written.
    fn commit(&mut self) -> usize {
        let written = self.write_index;
        self.write_index ^= 1;
        self.valid = true;
        written
    }
}

/// Estimated VRAM (bytes) for the two ping-pong TAA history targets at
/// `width x height` in `format`.
pub fn estimated_history_bytes(width: u32, height: u32, format: wgpu::TextureFormat) -> u64 {
    let bpp = u64::from(format.block_copy_size(None).unwrap_or(0));
    u64::from(width.max(1)) * u64::from(height.max(1)) * bpp * 2
}

struct HistoryTarget {
    #[allow(dead_code)]
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Temporal anti-aliasing resolve pass with ping-pong HDR history.
///
/// F2 (v0.3.1 memory audit): the two full-res history targets are allocated
/// lazily on the first [`Self::resolve`] and released by [`Self::release_history`]
/// when TAA is switched off, so a preset with `taa_enabled == false` holds no
/// history VRAM (33.18 MB at 1080p).
pub struct TaaPass {
    bgl: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    history: [Option<HistoryTarget>; 2],
    state: HistoryState,
    format: wgpu::TextureFormat,
}

impl TaaPass {
    /// Creates the pass and its resolve pipeline. The two ping-pong history
    /// textures are allocated lazily by the first [`Self::resolve`] at
    /// `width x height` in `format` (use the HDR scene format, `Rgba16Float`).
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let state = HistoryState::new(width, height);
        let history = [None, None];
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("taa_bgl"),
            entries: &[
                uniform_entry(0),
                texture_entry(1),
                depth_entry(2),
                texture_entry(3),
                sampler_entry(4),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("taa"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON_WGSL}\n{TAA_WGSL}").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("taa_pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("taa_resolve"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_resolve"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("taa_uniforms"),
            size: std::mem::size_of::<TaaUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("taa_history_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        Self {
            bgl,
            pipeline,
            sampler,
            uniform_buf,
            history,
            state,
            format,
        }
    }

    /// Recreates the history targets at the new size and invalidates history.
    /// A no-op when the size is unchanged so redundant resize events keep the
    /// accumulated history. When the history has not been allocated yet the
    /// new size is only recorded; the next [`Self::resolve`] allocates there.
    pub fn resize(&mut self, _device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if w == self.state.width && h == self.state.height {
            return;
        }
        self.state.resize(w, h);
        self.history = [None, None];
    }

    /// Frees both history targets (called when `taa_enabled` is switched off).
    /// The next [`Self::resolve`] reallocates them and starts history fresh.
    pub fn release_history(&mut self) {
        self.history = [None, None];
        self.state.reset();
    }

    /// Toggles history-target residency (`false` frees both full-res targets
    /// to 0 bytes VRAM; `true` allocates them at the current target size).
    pub fn set_enabled(&mut self, device: &wgpu::Device, enabled: bool) {
        if enabled {
            self.ensure_history(device);
        } else {
            self.release_history();
        }
    }

    /// `true` when both ping-pong history targets are currently allocated on the GPU.
    pub fn is_history_allocated(&self) -> bool {
        self.history.iter().all(|h| h.is_some())
    }

    /// Bytes currently held by the ping-pong history targets (`0` when released).
    pub fn allocated_history_bytes(&self) -> u64 {
        if self.is_history_allocated() {
            estimated_history_bytes(self.state.width, self.state.height, self.format)
        } else {
            0
        }
    }

    /// Allocates the ping-pong history targets if they are not resident.
    fn ensure_history(&mut self, device: &wgpu::Device) {
        let allocated = self.history.iter().all(|h| {
            h.as_ref().is_some_and(|t| {
                let s = t.texture.size();
                s.width == self.state.width && s.height == self.state.height
            })
        });
        if !allocated {
            self.history = [
                Some(create_history_target(
                    device,
                    self.format,
                    self.state.width,
                    self.state.height,
                    "taa_history_a",
                )),
                Some(create_history_target(
                    device,
                    self.format,
                    self.state.width,
                    self.state.height,
                    "taa_history_b",
                )),
            ];
        }
    }

    /// Halton(2, 3) sub-pixel jitter in `[-0.5, 0.5]` texel units (`+y` is down
    /// in screen/texel space). `sample_index` is the frame counter within the
    /// current camera cut; sample `n` uses Halton index `n + 1` so index 0 is
    /// already a valid low-discrepancy sample.
    pub fn jitter_offset(sample_index: u32) -> (f32, f32) {
        let n = sample_index.saturating_add(1);
        let x = radical_inverse(n, 2) - 0.5;
        let y = radical_inverse(n, 3) - 0.5;
        (x, y)
    }

    /// Applies the sub-pixel jitter to a projection matrix by offsetting rows
    /// 0/1 with the jitter times row 3 (`clip.w`), leaving the depth row (row 2)
    /// and the w row (row 3) untouched. `width`/`height` are the render-target
    /// dimensions in pixels; `jitter_offset`'s `+y` down is converted to NDC
    /// `+y` up.
    pub fn jitter_projection(proj: Mat4, sample_index: u32, width: f32, height: f32) -> Mat4 {
        let (jx, jy) = Self::jitter_offset(sample_index);
        let w = if width.is_finite() && width > 0.0 {
            width
        } else {
            1.0
        };
        let h = if height.is_finite() && height > 0.0 {
            height
        } else {
            1.0
        };
        let ox = 2.0 * jx / w;
        let oy = -2.0 * jy / h;
        let mut cols = proj.to_cols_array_2d();
        for col in cols.iter_mut() {
            let w_row = col[3];
            col[0] += ox * w_row;
            col[1] += oy * w_row;
        }
        Mat4::from_cols_array_2d(&cols)
    }

    /// Discards the temporal history (camera teleport / cut). The next
    /// [`Self::resolve`] returns the current frame unblended.
    pub fn reset_history(&mut self) {
        self.state.reset();
    }

    /// `true` when a resolved history frame exists and will be sampled.
    pub fn history_valid(&self) -> bool {
        self.state.valid
    }

    /// Current history target dimensions in pixels.
    pub fn history_size(&self) -> (u32, u32) {
        (self.state.width, self.state.height)
    }

    /// Resolves the current HDR frame against the previous history.
    ///
    /// Writes the resolved image into the ping-pong history target for this
    /// frame and returns its view; that view becomes the history input on the
    /// next call. `current` is the jittered HDR scene colour, `depth` the scene
    /// depth buffer at the same size. `params.enabled` is not checked here: the
    /// caller decides whether to run the pass, and should keep FXAA off (or
    /// reduce it) while TAA is active.
    pub fn resolve(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        current: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        cam: &TaaCamera,
        params: &TaaParams,
    ) -> &wgpu::TextureView {
        let params = params.sanitized();
        self.ensure_history(device);
        let history_valid =
            self.state.valid && cam.prev_view_proj.is_finite() && cam.inv_view_proj.is_finite();
        let uniforms = build_uniforms(
            cam,
            &params,
            self.state.width,
            self.state.height,
            history_valid,
        );
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let read_idx = self.state.read_target();
        let write_idx = self.state.write_target();
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("taa_bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(current),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &self.history[read_idx]
                            .as_ref()
                            .expect("taa history allocated")
                            .view,
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("taa_resolve_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.history[write_idx]
                        .as_ref()
                        .expect("taa history allocated")
                        .view,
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
            rpass.set_pipeline(&self.pipeline);
            rpass.set_bind_group(0, &bg, &[]);
            rpass.draw(0..3, 0..1);
        }
        let written = self.state.commit();
        debug_assert_eq!(written, write_idx);
        &self.history[written]
            .as_ref()
            .expect("taa history allocated")
            .view
    }
}

fn build_uniforms(
    cam: &TaaCamera,
    params: &TaaParams,
    width: u32,
    height: u32,
    history_valid: bool,
) -> TaaUniforms {
    let p = params.sanitized();
    let near = if cam.near.is_finite() && cam.near > 0.0 {
        cam.near
    } else {
        0.1
    };
    let far = if cam.far.is_finite() && cam.far > near {
        cam.far
    } else {
        near + 1000.0
    };
    TaaUniforms {
        prev_view_proj: cam.prev_view_proj.to_cols_array_2d(),
        inv_view_proj: cam.inv_view_proj.to_cols_array_2d(),
        params: [
            p.blend,
            p.sharpen,
            if history_valid { 1.0 } else { 0.0 },
            0.0,
        ],
        params2: [width.max(1) as f32, height.max(1) as f32, near, far],
    }
}

fn create_history_target(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    label: &'static str,
) -> HistoryTarget {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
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
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    HistoryTarget { texture, view }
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

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Vec3, Vec4};

    fn assert_wgsl_valid(name: &str, src: &str) {
        let module = wgpu::naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name} WGSL parse failed:\n{}", e.emit_to_string(src)));
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        );
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} WGSL validation failed: {e:?}"));
    }

    #[test]
    fn halton_jitter_values_match_definition() {
        // sample_index n -> Halton index n + 1 mapped from [0,1) to [-0.5,0.5).
        let (x0, y0) = TaaPass::jitter_offset(0);
        assert!((x0 - 0.0).abs() < 1e-6, "x0 = {x0}");
        assert!((y0 - (1.0 / 3.0 - 0.5)).abs() < 1e-6, "y0 = {y0}");

        let (x1, y1) = TaaPass::jitter_offset(1);
        assert!((x1 - (-0.25)).abs() < 1e-6, "x1 = {x1}");
        assert!((y1 - (2.0 / 3.0 - 0.5)).abs() < 1e-6, "y1 = {y1}");

        let (x2, y2) = TaaPass::jitter_offset(2);
        assert!((x2 - 0.25).abs() < 1e-6, "x2 = {x2}");
        assert!((y2 - (1.0 / 9.0 - 0.5)).abs() < 1e-6, "y2 = {y2}");

        let (x3, y3) = TaaPass::jitter_offset(3);
        assert!((x3 - (-0.375)).abs() < 1e-6, "x3 = {x3}");
        assert!((y3 - (4.0 / 9.0 - 0.5)).abs() < 1e-6, "y3 = {y3}");

        // Deterministic and saturating at the top of the u32 range.
        assert_eq!(TaaPass::jitter_offset(7), TaaPass::jitter_offset(7));
        let (xl, yl) = TaaPass::jitter_offset(u32::MAX);
        assert!(xl.is_finite() && yl.is_finite());
        assert!((-0.5..=0.5).contains(&xl) && (-0.5..=0.5).contains(&yl));
    }

    #[test]
    fn jitter_is_bounded_and_zero_mean() {
        const N: u32 = 1024;
        let mut sum_x = 0.0f64;
        let mut sum_y = 0.0f64;
        let mut distinct = std::collections::BTreeSet::new();
        for i in 0..N {
            let (x, y) = TaaPass::jitter_offset(i);
            assert!(x.is_finite() && y.is_finite(), "sample {i} not finite");
            assert!((-0.5..=0.5).contains(&x), "sample {i} x = {x}");
            assert!((-0.5..=0.5).contains(&y), "sample {i} y = {y}");
            sum_x += x as f64;
            sum_y += y as f64;
            distinct.insert((x.to_bits(), y.to_bits()));
        }
        let mean_x = sum_x / N as f64;
        let mean_y = sum_y / N as f64;
        assert!(
            mean_x.abs() < 0.005,
            "Halton(2) jitter mean not near zero: {mean_x}"
        );
        assert!(
            mean_y.abs() < 0.02,
            "Halton(3) jitter mean not near zero: {mean_y}"
        );
        // The sequence must actually spread over the texel, not repeat a point.
        assert!(
            distinct.len() > 500,
            "only {} distinct samples",
            distinct.len()
        );
    }

    #[test]
    fn jitter_projection_preserves_depth_row_and_stays_finite() {
        let proj = glam::camera::rh::proj::directx::perspective(
            76.0_f32.to_radians(),
            16.0 / 9.0,
            0.08,
            1200.0,
        );
        let sample = Vec4::new(1.0, 2.0, -5.0, 1.0);
        let base = proj * sample;
        for index in [0u32, 1, 2, 5, 17, 63] {
            let jittered = TaaPass::jitter_projection(proj, index, 1920.0, 1080.0);
            let cols = jittered.to_cols_array_2d();
            let base_cols = proj.to_cols_array_2d();
            for c in 0..4 {
                // Depth row (row 2) and w row (row 3) are byte-identical.
                assert_eq!(cols[c][2], base_cols[c][2], "depth row col {c}");
                assert_eq!(cols[c][3], base_cols[c][3], "w row col {c}");
                for r in 0..4 {
                    assert!(cols[c][r].is_finite());
                }
            }
            let out = jittered * sample;
            assert!((out.z - base.z).abs() < 1e-6);
            assert!((out.w - base.w).abs() < 1e-6);
            let (jx, jy) = TaaPass::jitter_offset(index);
            let expected_dx = (2.0 * jx / 1920.0) * base.w;
            let expected_dy = (-2.0 * jy / 1080.0) * base.w;
            assert!((out.x - base.x - expected_dx).abs() < 1e-4);
            assert!((out.y - base.y - expected_dy).abs() < 1e-4);
            // Jitter is sub-pixel: NDC shift is well under one pixel.
            assert!((out.x / out.w - base.x / base.w).abs() < 2.0 / 1920.0 + 1e-6);
            assert!((out.y / out.w - base.y / base.w).abs() < 2.0 / 1080.0 + 1e-6);
        }
        // Degenerate dimensions must not produce NaN/Inf.
        for (w, h) in [(0.0, 0.0), (-4.0, 8.0), (f32::NAN, f32::INFINITY)] {
            let m = TaaPass::jitter_projection(proj, 3, w, h);
            assert!(m.is_finite(), "non-finite matrix for {w}x{h}");
        }
    }

    #[test]
    fn taa_shader_parses_and_validates() {
        let src = format!("{COMMON_WGSL}\n{TAA_WGSL}");
        assert_wgsl_valid("taa.wgsl", &src);
        let module = wgpu::naga::front::wgsl::parse_str(&src).expect("taa.wgsl parse");
        let entries: Vec<&str> = module
            .entry_points
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert!(entries.contains(&"vs_main"), "entries: {entries:?}");
        assert!(entries.contains(&"fs_resolve"), "entries: {entries:?}");
    }

    #[test]
    fn history_ping_pong_and_reset_behaviour() {
        let mut state = HistoryState::new(1920, 1080);
        assert!(!state.valid);
        assert_eq!(state.write_target(), 0);
        assert_eq!(state.read_target(), 1);

        // Frame 0: history invalid, writes target 0, flips to 1.
        let first = state.commit();
        assert_eq!(first, 0);
        assert!(state.valid);
        assert_eq!(state.write_target(), 1);
        assert_eq!(state.read_target(), 0);

        // Frame 1: reads frame 0 (target 0), writes target 1.
        let second = state.commit();
        assert_eq!(second, 1);
        assert_eq!(state.write_target(), 0);
        assert_eq!(state.read_target(), 1);

        // Reset (camera cut): invalidates history and restarts at target 0.
        state.reset();
        assert!(!state.valid);
        assert_eq!(state.write_target(), 0);
        assert_eq!(state.read_target(), 1);

        // Resize clamps zero dimensions to 1 and invalidates history.
        state.commit();
        state.resize(0, 0);
        assert_eq!((state.width, state.height), (1, 1));
        assert!(!state.valid);
        assert_eq!(state.write_target(), 0);
        state.resize(2560, 1440);
        assert_eq!((state.width, state.height), (2560, 1440));
        assert!(!state.valid);
    }

    #[test]
    fn uniform_block_layout_and_packing() {
        assert_eq!(std::mem::size_of::<TaaUniforms>(), 160);
        assert_eq!(std::mem::size_of::<TaaUniforms>() % 16, 0);
        let zeroed = TaaUniforms::zeroed();
        let bytes = bytemuck::bytes_of(&zeroed);
        assert_eq!(bytes.len(), 160);

        let view_proj = glam::camera::rh::proj::directx::perspective(
            76.0_f32.to_radians(),
            16.0 / 9.0,
            0.08,
            1200.0,
        );
        let prev = Mat4::from_translation(Vec3::new(1.0, 0.0, 0.0)) * view_proj;
        let cam = TaaCamera::new(view_proj, prev, 0.08, 1200.0);
        let ident = cam.inv_view_proj * cam.view_proj;
        for i in 0..4 {
            for j in 0..4 {
                let expected = if i == j { 1.0 } else { 0.0 };
                assert!((ident.col(i)[j] - expected).abs() < 1e-4);
            }
        }
        assert_eq!(cam.prev_view_proj, prev);

        let params = TaaParams {
            enabled: true,
            blend: 5.0,
            sharpen: -3.0,
        };
        let u = build_uniforms(&cam, &params, 0, 1080, true);
        assert_eq!(u.params[0], 1.0); // blend clamped to 0..=1
        assert_eq!(u.params[1], 0.0); // sharpen clamped to 0..=2
        assert_eq!(u.params[2], 1.0); // history valid flag
        assert_eq!(u.params2[0], 1.0); // width clamped to >= 1
        assert_eq!(u.params2[1], 1080.0);
        assert_eq!(u.params2[2], 0.08);
        assert_eq!(u.params2[3], 1200.0);

        let invalid = build_uniforms(&cam, &TaaParams::default(), 1920, 1080, false);
        assert_eq!(invalid.params[0], 0.1);
        assert_eq!(invalid.params[2], 0.0);

        // Degenerate near/far fall back to finite values.
        let bad = TaaCamera::new(view_proj, prev, f32::NAN, -1.0);
        let u = build_uniforms(&bad, &TaaParams::default(), 16, 16, false);
        assert!(u.params2[2].is_finite() && u.params2[2] > 0.0);
        assert!(u.params2[3].is_finite() && u.params2[3] > u.params2[2]);
    }

    #[test]
    fn estimated_history_bytes_matches_rgba16f_ping_pong() {
        // 1920 * 1080 * 8 bytes/px (RGBA16F) * 2 ping-pong targets = 33,177,600 bytes (~33.18 MB).
        assert_eq!(
            estimated_history_bytes(1920, 1080, wgpu::TextureFormat::Rgba16Float),
            33_177_600
        );
        // 1x1 dummy / minimal clamped dimensions.
        assert_eq!(
            estimated_history_bytes(0, 0, wgpu::TextureFormat::Rgba16Float),
            16
        );
        assert_eq!(
            estimated_history_bytes(1280, 720, wgpu::TextureFormat::Rgba16Float),
            14_745_600
        );
    }
}
