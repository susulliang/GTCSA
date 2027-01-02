//! v0.3.1 WS-P1A: planar reflection fallback for wet/polished ground.
//!
//! [`PlanarPass`] owns two textures:
//!
//! * `planar_tex`/`planar_view` — the **mirrored-scene render target** (sized
//!   `width * res_scale` × `height * res_scale`, same format as the HDR scene).
//!   The integrator renders the scene into it with the mirrored camera from
//!   [`PlanarPass::mirror_camera`] (same opaque draw list as the main view).
//! * `out_tex`/`out_view` — the full-res **reflection result** produced by the
//!   sampling pipeline (`assets/shaders/planar_reflect.wgsl`):
//!   `rgb` = planar reflection radiance premultiplied by the coverage mask and
//!   intensity, `a` = ground coverage mask in `0..1`.
//!
//! # Integrator notes (I2)
//!
//! 1. Construct once with the scene render size, HDR format and
//!    `QualitySettings::planar_res_scale` (sanitised to `0.25..=1.0`):
//!    `PlanarPass::new(&device, wgpu::TextureFormat::Rgba16Float, w, h, res_scale)`.
//!    Call [`PlanarPass::resize`] when the scene render size changes.
//! 2. When `params.enabled`, render the mirrored scene into
//!    [`PlanarPass::planar_view`] **before** the planar encode call:
//!    ```ignore
//!    let (mirror_view, mirror_proj) = PlanarPass::mirror_camera(cam.view, cam.proj, params.plane_y);
//!    let mirror_view_proj = mirror_proj * mirror_view;
//!    // Clear planar_view (sky/clear colour), then replay the same opaque draw
//!    // list with `mirror_view_proj` and `mirror_view` as the view uniform.
//!    // The reflection matrix flips winding: reverse the front-face / cull mode
//!    // (or draw with cull_mode: None) for this pass.
//!    ```
//!    `mirror_camera` returns `(view * mirror_matrix(plane_y), proj)`; geometry
//!    below `plane_y` is not clipped by the shader, so the integrator may skip
//!    or clip draws whose bounds lie entirely below the plane. Optionally a
//!    clip plane at `y = plane_y` can be applied in the draw shaders if
//!    under-plane geometry is visible in the mirror.
//! 3. After the forward scene and the SSR pass, call:
//!    ```ignore
//!    let planar = planar_pass.encode(&mut encoder, &queue, &post.hdr_view, &post.depth_view,
//!                                     planar_pass.planar_view(), &cam, &params);
//!    ```
//!    `encode` returns `None` when disabled or when the pass has zero size.
//! 4. Blend into the HDR scene before bloom, preferring SSR where it hit:
//!    `hdr.rgb += planar.rgb * (1.0 - ssr.a)` (or `hdr.rgb += ssr.rgb + planar.rgb * (1.0 - ssr.a)`).
//!    Do not multiply `planar.rgb` by alpha again — it is premultiplied.
//! 5. The shader is loaded here with `common.wgsl` prepended; `PLANAR_SHADER_SRC`
//!    is the raw body if the integrator prefers to own the shader module.
//!
//! # Limitations
//!
//! * Ground mask is depth-derived: up-facing world normal (`wn.y`) and world Y
//!   within `height` of `plane_y`; no material or roughness buffer exists, so
//!   the roughness is a uniform constant ([`PlanarConfig::roughness`]).
//! * Distortion is a roughness-scaled UV offset (normal tilt + animated
//!   jitter), not a true blurred reflection; above roughness 0.35 the shader
//!   blends in a small current-frame HDR grab as a cheap rough fallback.
//! * No velocity buffer; jitter is driven by the pass frame index.
//! * One mirror plane per pass; hero plaza ground at `plane_y` (and optional
//!   glass planes by constructing a second pass with a different plane).

use crate::features::PlanarParams;
use crate::ssr::SsrCamera;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec4};
use std::sync::atomic::{AtomicU32, Ordering};

/// Default planar roughness for wet/polished ground (≈ 0.10–0.25 window).
pub const DEFAULT_PLANAR_ROUGHNESS: f32 = 0.15;
/// Default UV distortion strength for the roughness-driven offset.
pub const DEFAULT_PLANAR_DISTORT: f32 = 0.012;
/// Default screen-border fade width (fraction of the frame).
pub const DEFAULT_PLANAR_FADE: f32 = 0.08;
/// World-space Y band (metres) used when `PlanarParams::height` is 0.
pub const DEFAULT_PLANAR_HEIGHT: f32 = 0.35;

/// Raw WGSL body of `assets/shaders/planar_reflect.wgsl` (expects `common.wgsl` prepended).
pub const PLANAR_SHADER_SRC: &str = include_str!("../../../assets/shaders/planar_reflect.wgsl");

const COMMON_WGSL: &str = include_str!("../../../assets/shaders/common.wgsl");

/// World-space reflection matrix about the horizontal plane `y = plane_y`:
/// `(x, y, z) -> (x, 2 * plane_y - y, z)`. Symmetric and its own inverse.
pub fn mirror_matrix(plane_y: f32) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(1.0, 0.0, 0.0, 0.0),
        Vec4::new(0.0, -1.0, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 1.0, 0.0),
        Vec4::new(0.0, 2.0 * plane_y, 0.0, 1.0),
    )
}

/// Mirrored camera for the planar reflection render: `(view * M, proj)`.
///
/// The world mirror matrix `M = mirror_matrix(plane_y)` is applied on the right
/// of the view matrix; the projection is unchanged. Because `M` has determinant
/// `-1`, triangle winding is reversed in the mirrored pass — the integrator
/// must flip the front-face/cull mode (or disable culling) for that pass.
pub fn mirror_camera(view: Mat4, proj: Mat4, plane_y: f32) -> (Mat4, Mat4) {
    (view * mirror_matrix(plane_y), proj)
}

/// Mirrored view-projection (`proj * view * M`) for the planar reflection render.
pub fn mirror_view_proj(view: Mat4, proj: Mat4, plane_y: f32) -> Mat4 {
    let (mirror_view, mirror_proj) = mirror_camera(view, proj, plane_y);
    mirror_proj * mirror_view
}

/// Default planar reflection intensity multiplier when wet.
pub const DEFAULT_PLANAR_INTENSITY: f32 = 1.0;

/// Maps surface wetness (`0.0..=1.0`) to a planar reflection intensity
/// multiplier. Dry plazas (`wetness <= 0.01`) return `0.0` so matte granite
/// shows no mirror plane; light dampness stays subtle (`<= 0.06` at `0.02`),
/// ramping smoothly to `1.0` for rain and monsoon.
pub fn planar_wetness_intensity(wetness: f32) -> f32 {
    if !wetness.is_finite() {
        return 0.0;
    }
    let w = wetness.clamp(0.0, 1.0);
    if w <= 0.01 {
        return 0.0;
    }
    let t = ((w - 0.01) / (0.65 - 0.01)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Uniform tuning knobs for the planar sampling shader.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanarConfig {
    pub roughness: f32,
    pub distort: f32,
    pub fade: f32,
    pub intensity: f32,
}

impl Default for PlanarConfig {
    fn default() -> Self {
        Self {
            roughness: DEFAULT_PLANAR_ROUGHNESS,
            distort: DEFAULT_PLANAR_DISTORT,
            fade: DEFAULT_PLANAR_FADE,
            intensity: DEFAULT_PLANAR_INTENSITY,
        }
    }
}

impl PlanarConfig {
    /// Replaces non-finite values with defaults and clamps into shader range.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            roughness: finite(self.roughness, DEFAULT_PLANAR_ROUGHNESS).clamp(0.0, 1.0),
            distort: finite(self.distort, DEFAULT_PLANAR_DISTORT).clamp(0.0, 0.1),
            fade: finite(self.fade, DEFAULT_PLANAR_FADE).clamp(0.0, 0.5),
            intensity: finite(self.intensity, DEFAULT_PLANAR_INTENSITY).clamp(0.0, 4.0),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct PlanarUniforms {
    view: [[f32; 4]; 4],
    proj: [[f32; 4]; 4],
    inv_view: [[f32; 4]; 4],
    inv_proj: [[f32; 4]; 4],
    cam_pos_plane: [f32; 4],
    params: [f32; 4],
    params2: [f32; 4],
    target_size: [f32; 4],
}

impl PlanarUniforms {
    fn new(
        cam: &SsrCamera,
        params: &PlanarParams,
        cfg: &PlanarConfig,
        frame: u32,
        out_size: (u32, u32),
        planar_size: (u32, u32),
    ) -> Self {
        Self {
            view: cam.view.to_cols_array_2d(),
            proj: cam.proj.to_cols_array_2d(),
            inv_view: cam.inv_view.to_cols_array_2d(),
            inv_proj: cam.inv_proj.to_cols_array_2d(),
            cam_pos_plane: [cam.pos.x, cam.pos.y, cam.pos.z, params.plane_y],
            params: [params.height, cfg.roughness, cfg.intensity, cfg.distort],
            params2: [params.res_scale, cfg.fade, frame as f32, cam.far.max(1.0)],
            target_size: [
                out_size.0 as f32,
                out_size.1 as f32,
                planar_size.0 as f32,
                planar_size.1 as f32,
            ],
        }
    }
}

/// Planar reflection fallback pass. See the module docs for integration steps.
///
/// F3/F7 (v0.3.1 memory audit): the mirrored-scene and result targets are both
/// allocated at the mirror resolution (`planar_target_dims`, 0.5x/0.75x scene)
/// instead of a full-res `out` target, and they are only allocated while
/// [`Self::set_enabled`] has been called with `true` (1x1 placeholders
/// otherwise). The additive composite pass samples the result with a linear
/// sampler, so the lower-res result is upsampled for free.
pub struct PlanarPass {
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    planar_tex: wgpu::Texture,
    planar_view: wgpu::TextureView,
    out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    res_scale: f32,
    allocated: bool,
    planar_size: (u32, u32),
    config: PlanarConfig,
    frame: AtomicU32,
}

impl PlanarPass {
    /// Creates the mirrored-scene render target, the full-res reflection result
    /// target, the sampling pipeline and its uniform buffer.
    ///
    /// `format` is the HDR scene format (used for both targets). `res_scale`
    /// is clamped to `0.25..=1.0`; `width`/`height` are the scene render
    /// dimensions and may be zero (the pass stays inactive until
    /// [`Self::resize`]).
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        res_scale: f32,
    ) -> Self {
        let res_scale = sanitize_res_scale(res_scale);
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("planar_bgl"),
            entries: &[
                uniform_entry(0),
                tex2d_entry(1),
                depth_entry(2),
                tex2d_entry(3),
                sampler_entry(4),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("planar_reflect.wgsl"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON_WGSL}\n{PLANAR_SHADER_SRC}").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("planar_pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("planar_reflect"),
            layout: Some(&layout),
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
                entry_point: Some("fs_main"),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("planar_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("planar_uniforms"),
            size: std::mem::size_of::<PlanarUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let planar_size = planar_target_dims(width, height, res_scale);
        // 1x1 placeholders until `set_enabled(device, true)` allocates the
        // mirror-resolution targets (F7 lazy allocation).
        let (planar_tex, planar_view) =
            create_target(device, "planar_mirror_target", (1, 1), format);
        let (out_tex, out_view) = create_target(device, "planar_out_target", (1, 1), format);

        Self {
            device: device.clone(),
            pipeline,
            bgl,
            sampler,
            uniform_buf,
            planar_tex,
            planar_view,
            out_tex,
            out_view,
            format,
            width,
            height,
            res_scale,
            allocated: false,
            planar_size,
            config: PlanarConfig::default(),
            frame: AtomicU32::new(0),
        }
    }

    /// Allocates the mirror and result targets when `enabled` and frees them
    /// (back to 1x1 placeholders) when disabled. Safe to call every frame.
    pub fn set_enabled(&mut self, device: &wgpu::Device, enabled: bool) {
        if self.allocated == enabled {
            return;
        }
        self.allocated = enabled;
        self.recreate_targets(device);
    }

    /// `true` when the mirror/result targets are currently allocated.
    pub fn is_allocated(&self) -> bool {
        self.allocated
    }

    /// Recreates both targets for a new scene size, keeping `res_scale` and the
    /// current config. Zero dimensions deactivate the pass.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        if self.allocated {
            self.recreate_targets(device);
        } else {
            self.planar_size = planar_target_dims(width, height, self.res_scale);
        }
    }

    /// Replaces the planar render-target resolution scale (clamped to
    /// `0.25..=1.0`) and recreates the mirrored-scene target.
    pub fn set_res_scale(&mut self, device: &wgpu::Device, res_scale: f32) {
        let res_scale = sanitize_res_scale(res_scale);
        if (res_scale - self.res_scale).abs() < 1e-6 {
            return;
        }
        self.res_scale = res_scale;
        if self.allocated {
            self.recreate_targets(device);
        } else {
            self.planar_size = planar_target_dims(self.width, self.height, res_scale);
        }
    }

    fn recreate_targets(&mut self, device: &wgpu::Device) {
        let planar_size = planar_target_dims(self.width, self.height, self.res_scale);
        self.planar_size = planar_size;
        let want = if self.allocated { planar_size } else { (1, 1) };
        let (tex, view) = create_target(device, "planar_mirror_target", want, self.format);
        self.planar_tex = tex;
        self.planar_view = view;
        // F3: the sampling output is produced at mirror resolution too; the
        // composite pass upsamples it with its linear sampler.
        let (tex, view) = create_target(device, "planar_out_target", want, self.format);
        self.out_tex = tex;
        self.out_view = view;
    }

    /// The mirrored-scene render target view (same format as the HDR scene).
    /// Render the scene into it with [`Self::mirror_camera`].
    pub fn planar_view(&self) -> &wgpu::TextureView {
        &self.planar_view
    }

    /// The sampling pipeline's output target view (`rgb` premultiplied,
    /// `a` = ground coverage mask).
    pub fn out_view(&self) -> &wgpu::TextureView {
        &self.out_view
    }

    /// Scene render size as last passed to [`Self::new`]/[`Self::resize`].
    pub fn scene_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Mirrored-scene target size in pixels (always at least 1×1).
    pub fn planar_size(&self) -> (u32, u32) {
        self.planar_size
    }

    /// Output target size in pixels (always at least 1×1). F3: the result is
    /// rendered at the mirror resolution and upsampled by the composite pass.
    pub fn out_size(&self) -> (u32, u32) {
        self.planar_size
    }

    pub fn res_scale(&self) -> f32 {
        self.res_scale
    }

    /// Replaces the sampling tuning (sanitised).
    pub fn set_config(&mut self, config: PlanarConfig) {
        self.config = config.sanitized();
    }

    pub fn config(&self) -> PlanarConfig {
        self.config
    }

    /// `true` when the pass has a non-zero scene size.
    pub fn is_active(&self) -> bool {
        self.width > 0 && self.height > 0
    }

    /// Encodes the planar sampling pass: projects `planar` onto the ground
    /// plane (`y = params.plane_y`) and writes the full-res result target.
    ///
    /// `hdr` and `depth` are the scene's full-resolution colour/depth views;
    /// `planar` is the mirrored-scene view ([`Self::planar_view`], or an
    /// external target of the same aspect). Returns the result view, or `None`
    /// when disabled or when the pass has zero size.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        planar: &wgpu::TextureView,
        cam: &SsrCamera,
        params: &PlanarParams,
    ) -> Option<&wgpu::TextureView> {
        let params = params.sanitized();
        let cfg = self.config.sanitized();
        if !pass_should_run(&params, self.width, self.height)
            || !self.allocated
            || cfg.intensity <= 0.0
        {
            return None;
        }
        let frame = self.frame.fetch_add(1, Ordering::Relaxed);
        let out_size = self.out_size();
        let uniforms = PlanarUniforms::new(cam, &params, &cfg, frame, out_size, self.planar_size);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("planar_bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(hdr),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(planar),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("planar_reflect_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.out_view,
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
        rpass.set_pipeline(&self.pipeline);
        rpass.set_bind_group(0, &bg, &[]);
        rpass.draw(0..3, 0..1);
        drop(rpass);
        Some(&self.out_view)
    }
}

/// Pure gate shared by [`PlanarPass::encode`] and the unit tests.
fn pass_should_run(params: &PlanarParams, width: u32, height: u32) -> bool {
    params.enabled && width > 0 && height > 0
}

/// Clamps a resolution scale to the supported `0.25..=1.0` window, replacing
/// non-finite values with the default `0.5`.
pub fn sanitize_res_scale(res_scale: f32) -> f32 {
    if res_scale.is_finite() {
        res_scale.clamp(0.25, 1.0)
    } else {
        0.5
    }
}

/// Output target dimensions for a scene size (never zero).
pub fn out_dims(width: u32, height: u32) -> (u32, u32) {
    (width.max(1), height.max(1))
}

/// Mirrored-scene target dimensions for a scene size and resolution scale
/// (never zero; `0.25..=1.0` scale, rounded to the nearest pixel).
pub fn planar_target_dims(width: u32, height: u32, res_scale: f32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (1, 1);
    }
    let s = sanitize_res_scale(res_scale);
    let w = (width as f32 * s).round() as u32;
    let h = (height as f32 * s).round() as u32;
    (w.max(1), h.max(1))
}

fn create_target(
    device: &wgpu::Device,
    label: &'static str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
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
    use glam::Vec3;
    use wgpu::naga::front::wgsl;
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

    fn assert_wgsl_valid(name: &str, src: &str) {
        let module = wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name} WGSL parse failed:\n{}", e.emit_to_string(src)));
        let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} WGSL validation failed: {e:?}"));
    }

    fn test_camera() -> SsrCamera {
        let pos = Vec3::new(-62.0, 1.8, -12.0);
        let view = glam::camera::rh::view::look_at_mat4(pos, Vec3::new(-50.0, 1.1, -14.8), Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(
            58f32.to_radians(),
            16.0 / 9.0,
            0.1,
            300.0,
        );
        SsrCamera::new(view, proj, pos, 0.1, 300.0)
    }

    #[test]
    fn planar_wgsl_parses_and_validates() {
        assert_wgsl_valid(
            "planar_reflect.wgsl",
            &format!("{COMMON_WGSL}\n{PLANAR_SHADER_SRC}"),
        );
        assert_wgsl_valid("planar_reflect.wgsl (standalone)", PLANAR_SHADER_SRC);
    }

    #[test]
    fn planar_uniform_layout_matches_wgsl() {
        // 4 mat4x4 + 4 vec4 = 320 bytes, 16-byte aligned.
        assert_eq!(std::mem::size_of::<PlanarUniforms>(), 320);
        let params = PlanarParams {
            enabled: true,
            res_scale: 0.5,
            plane_y: 0.25,
            height: 2.0,
        };
        let u = PlanarUniforms::new(
            &test_camera(),
            &params,
            &PlanarConfig::default(),
            3,
            (1920, 1080),
            (960, 540),
        );
        assert_eq!(u.cam_pos_plane[3], 0.25);
        assert_eq!(
            u.params,
            [2.0, DEFAULT_PLANAR_ROUGHNESS, 1.0, DEFAULT_PLANAR_DISTORT]
        );
        assert_eq!(u.params2[0], 0.5);
        assert_eq!(u.params2[1], DEFAULT_PLANAR_FADE);
        assert_eq!(u.params2[2], 3.0);
        assert_eq!(u.target_size, [1920.0, 1080.0, 960.0, 540.0]);
        assert_eq!(bytemuck::bytes_of(&u).len(), 320);
    }

    #[test]
    fn mirror_matrix_is_symmetric_involution_about_plane() {
        for plane_y in [0.0, 0.25, -3.5, 12.0] {
            let m = mirror_matrix(plane_y);
            // The linear 3x3 part is symmetric (reflection across the plane);
            // the affine translation column carries 2 * plane_y.
            let lin = glam::Mat3::from_mat4(m);
            assert_eq!(lin.transpose(), lin);
            assert_eq!(m.w_axis.y, 2.0 * plane_y);
            // Involution: M * M == I.
            let mm = m * m;
            for i in 0..4 {
                for j in 0..4 {
                    let expected = if i == j { 1.0 } else { 0.0 };
                    assert!(
                        (mm.col(i)[j] - expected).abs() < 1e-5,
                        "plane_y {plane_y} M*M[{i}][{j}] = {}",
                        mm.col(i)[j]
                    );
                }
            }
            // Point mapping: x/z unchanged, y' = 2 * plane_y - y.
            let p = Vec3::new(1.5, 4.0, -2.0);
            let r = m.transform_point3(p);
            assert!((r.x - p.x).abs() < 1e-5);
            assert!((r.z - p.z).abs() < 1e-5);
            assert!((r.y - (2.0 * plane_y - p.y)).abs() < 1e-5);
            // Points on the plane are fixed.
            let on = Vec3::new(3.0, plane_y, -7.0);
            let fixed = m.transform_point3(on);
            assert!((fixed - on).length() < 1e-5);
        }
    }

    #[test]
    fn mirror_camera_flips_winding_and_fixes_plane_points() {
        let cam = test_camera();
        let plane_y = 0.25;
        let (mirror_view, mirror_proj) = mirror_camera(cam.view, cam.proj, plane_y);
        assert_eq!(mirror_proj, cam.proj);
        assert_eq!(mirror_view, cam.view * mirror_matrix(plane_y));

        // The mirrored view matrix has negative determinant relative to the
        // rigid view (reflection), i.e. winding flips.
        let det_view = cam.view.determinant();
        let det_mirror = mirror_view.determinant();
        assert!(det_view * det_mirror < 0.0);
        assert!((det_mirror + det_view).abs() < 1e-3);

        // Points on the mirror plane project identically in both cameras.
        let on_plane = Vec3::new(-55.0, plane_y, -13.0);
        let a = cam.proj * cam.view * on_plane.extend(1.0);
        let b = mirror_proj * mirror_view * on_plane.extend(1.0);
        assert!((a - b).length() < 1e-4);

        // A point above the plane maps to its mirror image below the plane.
        let above = Vec3::new(-55.0, plane_y + 2.0, -13.0);
        let m = mirror_view.transform_point3(above);
        let expected = cam
            .view
            .transform_point3(Vec3::new(-55.0, plane_y - 2.0, -13.0));
        assert!((m - expected).length() < 1e-4);

        // `mirror_view_proj` agrees with `mirror_proj * mirror_view`.
        let vp = mirror_view_proj(cam.view, cam.proj, plane_y);
        let vp2 = mirror_proj * mirror_view;
        for i in 0..4 {
            for j in 0..4 {
                assert!((vp.col(i)[j] - vp2.col(i)[j]).abs() < 1e-4);
            }
        }
        // Mirrored matrices stay finite.
        for c in vp.to_cols_array() {
            assert!(c.is_finite());
        }
    }

    #[test]
    fn res_scale_and_target_dims_are_clamped_and_non_zero() {
        assert_eq!(sanitize_res_scale(0.5), 0.5);
        assert_eq!(sanitize_res_scale(0.0), 0.25);
        assert_eq!(sanitize_res_scale(-2.0), 0.25);
        assert_eq!(sanitize_res_scale(9.0), 1.0);
        assert_eq!(sanitize_res_scale(f32::NAN), 0.5);
        assert_eq!(sanitize_res_scale(f32::INFINITY), 0.5);

        assert_eq!(planar_target_dims(1920, 1080, 0.5), (960, 540));
        assert_eq!(planar_target_dims(1920, 1080, 0.25), (480, 270));
        assert_eq!(planar_target_dims(1920, 1080, 1.0), (1920, 1080));
        assert_eq!(planar_target_dims(1920, 1080, 5.0), (1920, 1080));
        assert_eq!(planar_target_dims(1920, 1080, 0.0), (480, 270));
        // Zero scene dimensions never create zero-sized textures.
        assert_eq!(planar_target_dims(0, 1080, 0.5), (1, 1));
        assert_eq!(planar_target_dims(1920, 0, 0.5), (1, 1));
        assert_eq!(out_dims(0, 0), (1, 1));
        assert_eq!(out_dims(1920, 1080), (1920, 1080));
        // Tiny sizes stay at least 1 px.
        assert_eq!(planar_target_dims(1, 1, 0.25), (1, 1));
    }

    #[test]
    fn config_sanitisation_clamps_and_replaces_non_finite() {
        assert_eq!(PlanarConfig::default().sanitized(), PlanarConfig::default());
        let c = PlanarConfig {
            roughness: f32::NAN,
            distort: -1.0,
            fade: 2.0,
            intensity: f32::NAN,
        }
        .sanitized();
        assert_eq!(c.roughness, DEFAULT_PLANAR_ROUGHNESS);
        assert_eq!(c.distort, 0.0);
        assert_eq!(c.fade, 0.5);
        assert_eq!(c.intensity, DEFAULT_PLANAR_INTENSITY);
        let c = PlanarConfig {
            roughness: 9.0,
            distort: 9.0,
            fade: f32::NAN,
            intensity: 9.0,
        }
        .sanitized();
        assert_eq!(c.roughness, 1.0);
        assert_eq!(c.distort, 0.1);
        assert_eq!(c.fade, DEFAULT_PLANAR_FADE);
        assert_eq!(c.intensity, 4.0);
        assert!((0.10..=0.25).contains(&DEFAULT_PLANAR_ROUGHNESS));
    }

    #[test]
    fn wetness_intensity_gates_dry_plazas_and_ramps_smoothly() {
        assert_eq!(planar_wetness_intensity(0.0), 0.0);
        assert_eq!(planar_wetness_intensity(0.01), 0.0);
        assert!(planar_wetness_intensity(0.02) <= 0.06);
        assert_eq!(planar_wetness_intensity(f32::NAN), 0.0);
        assert_eq!(planar_wetness_intensity(-1.0), 0.0);
        let damp = planar_wetness_intensity(0.14);
        let rain = planar_wetness_intensity(0.35);
        let wet = planar_wetness_intensity(1.0);
        assert!(damp > 0.02 && damp < rain);
        assert!(rain < wet);
        assert_eq!(wet, 1.0);
        assert_eq!(planar_wetness_intensity(2.0), 1.0);
    }

    #[test]
    fn pass_gate_requires_enabled_and_positive_size() {
        let base = PlanarParams {
            enabled: true,
            res_scale: 0.5,
            plane_y: 0.0,
            height: 0.0,
        };
        assert!(pass_should_run(&base, 1920, 1080));
        assert!(!pass_should_run(
            &PlanarParams {
                enabled: false,
                ..base
            },
            1920,
            1080
        ));
        assert!(!pass_should_run(&base, 0, 1080));
        assert!(!pass_should_run(&base, 1920, 0));
        // Default params are disabled.
        assert!(!pass_should_run(&PlanarParams::default(), 1920, 1080));
    }
}
