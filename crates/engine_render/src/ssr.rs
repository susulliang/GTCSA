//! v0.3.1 WS-P1A: half-resolution screen-space reflections.
//!
//! [`SsrPass`] owns a half-res `Rgba16Float` reflection target, its fullscreen
//! ray-march pipeline (`assets/shaders/ssr.wgsl`) and the uniform buffer that
//! feeds it. It reads the scene HDR colour and scene depth views owned by
//! [`crate::post::PostSystem`] and writes a reflection-only target:
//!
//! * `rgb` = reflection radiance already premultiplied by the coverage mask and
//!   `SsrParams::intensity`,
//! * `a`   = coverage mask in `0..1` (`1 - a` is the SSR-miss weight the planar
//!   fallback uses; see [`crate::planar::PlanarPass`]).
//!
//! # Integrator notes (I2)
//!
//! 1. Construct once with the scene render size and HDR format:
//!    `SsrPass::new(&device, wgpu::TextureFormat::Rgba16Float, w, h)`.
//!    Call [`SsrPass::resize`] whenever `PostSystem::render_size` changes.
//! 2. After the forward scene pass has written `hdr_view`/`depth_view` (and
//!    before the viewmodel pass clears depth), call:
//!    ```ignore
//!    let cam = SsrCamera::from_params(&camera_params, NEAR, FAR);
//!    let ssr = ssr_pass.encode(&mut encoder, &queue, &post.hdr_view, &post.depth_view, &cam, &params);
//!    ```
//!    `encode` returns `None` when SSR is disabled, the target has zero size,
//!    `steps == 0` or `intensity <= 0`; treat that as "no SSR this frame".
//! 3. Composite the returned view **additively into the HDR scene before
//!    bloom** (so reflections bloom and tonemap with the rest of the scene):
//!    bind it with `BlendState { color: One + One, alpha: One + One }` in a
//!    fullscreen composite pass, or sample it in the post composite shader as
//!    `hdr.rgb += ssr_tex.rgb` (RGB is already mask- and intensity-weighted).
//!    Do **not** multiply RGB by alpha again — it is premultiplied.
//! 4. If planar reflections are also enabled, compute the planar pass from the
//!    same `hdr_view`/`depth_view` and blend it with the SSR miss weight:
//!    `hdr.rgb += planar.rgb * (1.0 - ssr.a)` (or `ssr.rgb + planar.rgb * (1.0 - ssr.a)`).
//! 5. The shader is loaded here with `common.wgsl` prepended (the same way
//!    `RenderContext::load_shader_with_common` does), so the pass does not
//!    depend on `context.rs` being edited. If the integrator prefers to own the
//!    shader module, `SSR_SHADER_SRC` is the raw body and expects `common.wgsl`
//!    first.
//!
//! # Limitations
//!
//! * No G-buffer exists: normals are reconstructed from depth derivatives
//!   (closest-neighbour, silhouette confidence), so thin geometry and pixels on
//!   depth discontinuities lose reflections.
//! * Roughness is a uniform constant ([`SsrConfig::roughness`], default
//!   [`DEFAULT_SSR_ROUGHNESS`] = 0.18, tuned for wet/polished ground, glass and
//!   car paint). A future MRT roughness buffer can replace `u_ssr.params.z`
//!   per pixel without changing the pass API.
//! * No velocity buffer: rays are jittered per frame with the pass frame index
//!   to break banding; temporal reuse/reprojection is left to a future TAA hook.
//! * Sky pixels are skipped; misses (off-screen, behind geometry, rough fade)
//!   leave `a = 0` for the planar fallback or the existing environment fallback.

use crate::features::SsrParams;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::sync::atomic::{AtomicU32, Ordering};

/// Default uniform roughness for SSR (wet/polished ground ≈ 0.10–0.25).
pub const DEFAULT_SSR_ROUGHNESS: f32 = 0.18;
/// Default depth thickness (metres) used to accept a ray/depth crossing.
pub const DEFAULT_SSR_THICKNESS: f32 = 0.35;
/// Default screen-border fade width (fraction of the frame).
pub const DEFAULT_SSR_FADE: f32 = 0.08;

/// Maps surface wetness (`0.0..=1.0`) to an SSR intensity multiplier.
/// Dry rustic ceramic / glazed stone keeps a crisp satin reflection (`0.36` at
/// `wetness == 0.0`), ramping smoothly up to `1.0` for rain and monsoon.
pub fn ssr_wetness_intensity(wetness: f32) -> f32 {
    if !wetness.is_finite() {
        return 0.36;
    }
    let w = wetness.clamp(0.0, 1.0);
    let t = (w / 0.55).clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    0.36 + 0.64 * s
}

/// Raw WGSL body of `assets/shaders/ssr.wgsl` (expects `common.wgsl` prepended).
pub const SSR_SHADER_SRC: &str = include_str!("../../../assets/shaders/ssr.wgsl");

const COMMON_WGSL: &str = include_str!("../../../assets/shaders/common.wgsl");

/// Uniform tuning knobs for the SSR ray march.
///
/// `roughness` stands in for the missing per-pixel roughness buffer; values
/// around 0.10–0.25 read as wet/polished ground, glass and car paint. Above
/// ~0.28 the shader fades reflections out completely (`rough_fade`), so rough
/// concrete does not mirror the scene. `thickness` is the view-space depth
/// tolerance for a ray/depth crossing; `fade` is the width of the screen-edge
/// fade in UV units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SsrConfig {
    pub roughness: f32,
    pub thickness: f32,
    pub fade: f32,
}

impl Default for SsrConfig {
    fn default() -> Self {
        Self {
            roughness: DEFAULT_SSR_ROUGHNESS,
            thickness: DEFAULT_SSR_THICKNESS,
            fade: DEFAULT_SSR_FADE,
        }
    }
}

impl SsrConfig {
    /// Replaces non-finite values with defaults and clamps into shader range.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            roughness: finite(self.roughness, DEFAULT_SSR_ROUGHNESS).clamp(0.0, 1.0),
            thickness: finite(self.thickness, DEFAULT_SSR_THICKNESS).clamp(0.05, 5.0),
            fade: finite(self.fade, DEFAULT_SSR_FADE).clamp(0.0, 0.5),
        }
    }
}

/// Camera inputs for the screen-space passes.
///
/// `view`/`proj` follow the engine convention: right-handed view space looking
/// down `-Z`, DirectX-style depth in `[0, 1]` (near = 0, far = 1). The inverse
/// matrices are stored explicitly so the shader never inverts a matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SsrCamera {
    pub view: Mat4,
    pub proj: Mat4,
    pub inv_view: Mat4,
    pub inv_proj: Mat4,
    pub pos: Vec3,
    pub near: f32,
    pub far: f32,
}

impl SsrCamera {
    /// Builds a camera from view/projection matrices, deriving the inverses.
    pub fn new(view: Mat4, proj: Mat4, pos: Vec3, near: f32, far: f32) -> Self {
        Self {
            view,
            proj,
            inv_view: view.inverse(),
            inv_proj: proj.inverse(),
            pos,
            near,
            far,
        }
    }

    /// Builds a camera from the renderer's [`crate::renderer::CameraParams`].
    /// `CameraParams` carries no near/far, so the integrator passes the same
    /// clip planes it used to build `proj`.
    pub fn from_params(cam: &crate::renderer::CameraParams, near: f32, far: f32) -> Self {
        Self::new(cam.view, cam.proj, cam.pos, near, far)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct SsrUniforms {
    view: [[f32; 4]; 4],
    proj: [[f32; 4]; 4],
    inv_view: [[f32; 4]; 4],
    inv_proj: [[f32; 4]; 4],
    cam_pos: [f32; 4],
    params: [f32; 4],
    params2: [f32; 4],
    target_size: [f32; 4],
}

impl SsrUniforms {
    fn new(
        cam: &SsrCamera,
        params: &SsrParams,
        cfg: &SsrConfig,
        frame: u32,
        target: (u32, u32),
    ) -> Self {
        Self {
            view: cam.view.to_cols_array_2d(),
            proj: cam.proj.to_cols_array_2d(),
            inv_view: cam.inv_view.to_cols_array_2d(),
            inv_proj: cam.inv_proj.to_cols_array_2d(),
            cam_pos: [cam.pos.x, cam.pos.y, cam.pos.z, cam.near],
            params: [
                params.intensity,
                params.max_dist,
                cfg.roughness,
                cfg.thickness,
            ],
            params2: [
                params.steps as f32,
                cfg.fade,
                frame as f32,
                cam.far.max(0.0),
            ],
            target_size: [
                target.0 as f32,
                target.1 as f32,
                target.0 as f32,
                target.1 as f32,
            ],
        }
    }
}

/// Half-res SSR pass. See the module docs for integration steps.
///
/// F7 (v0.3.1 memory audit): the reflection target is allocated lazily when
/// [`Self::set_enabled`] is called with `true` and replaced by a 1x1
/// placeholder when disabled, so presets with SSR off hold no reflection VRAM.
pub struct SsrPass {
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    target_tex: wgpu::Texture,
    target_view: wgpu::TextureView,
    hdr_format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    half_res: bool,
    allocated: bool,
    target_size: (u32, u32),
    config: SsrConfig,
    frame: AtomicU32,
}

impl SsrPass {
    /// Creates the pipeline, bind group layout, uniform buffer and half-res
    /// reflection target. `width`/`height` are the scene render dimensions; a
    /// zero dimension is accepted (the pass stays inactive until [`Self::resize`]
    /// supplies a non-zero size, while the GPU target is kept at 1×1).
    pub fn new(
        device: &wgpu::Device,
        hdr_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ssr_bgl"),
            entries: &[
                uniform_entry(0),
                tex2d_entry(1),
                depth_entry(2),
                sampler_entry(3),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ssr.wgsl"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON_WGSL}\n{SSR_SHADER_SRC}").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ssr_pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ssr"),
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
                    format: hdr_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ssr_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ssr_uniforms"),
            size: std::mem::size_of::<SsrUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let half_res = true;
        let target_size = target_dims(width, height, half_res);
        // Placeholder only until `set_enabled(device, true)` allocates the
        // real half-res target (F7 lazy allocation).
        let (target_tex, target_view) = create_target(device, (1, 1), hdr_format);

        Self {
            device: device.clone(),
            pipeline,
            bgl,
            sampler,
            uniform_buf,
            target_tex,
            target_view,
            hdr_format,
            width,
            height,
            half_res,
            allocated: false,
            target_size,
            config: SsrConfig::default(),
            frame: AtomicU32::new(0),
        }
    }

    /// Allocates the reflection target when `enabled` and frees it (back to a
    /// 1x1 placeholder) when disabled. Safe to call every frame; no-op when
    /// the state already matches.
    pub fn set_enabled(&mut self, device: &wgpu::Device, enabled: bool) {
        if self.allocated == enabled {
            return;
        }
        self.allocated = enabled;
        let size = if enabled {
            target_dims(self.width, self.height, self.half_res)
        } else {
            (1, 1)
        };
        let (tex, view) = create_target(device, size, self.hdr_format);
        self.target_tex = tex;
        self.target_view = view;
        if enabled {
            self.target_size = size;
        }
    }

    /// Recreates the reflection target for a new scene size. Keeps the current
    /// half-res/full-res mode and config. Zero dimensions deactivate the pass.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        let size = target_dims(width, height, self.half_res);
        self.target_size = size;
        if self.allocated {
            let (tex, view) = create_target(device, size, self.hdr_format);
            self.target_tex = tex;
            self.target_view = view;
        }
    }

    /// Switches the reflection target between half and full resolution,
    /// recreating it from the stored scene size when allocated.
    pub fn set_half_res(&mut self, device: &wgpu::Device, half_res: bool) {
        if self.half_res == half_res {
            return;
        }
        self.half_res = half_res;
        let size = target_dims(self.width, self.height, self.half_res);
        self.target_size = size;
        if self.allocated {
            let (tex, view) = create_target(device, size, self.hdr_format);
            self.target_tex = tex;
            self.target_view = view;
        }
    }

    /// `true` when the GPU reflection target is currently allocated.
    pub fn is_allocated(&self) -> bool {
        self.allocated
    }

    /// `true` when the target resolution is half of the scene size.
    pub fn half_res(&self) -> bool {
        self.half_res
    }

    /// Scene render size as last passed to [`Self::new`]/[`Self::resize`].
    pub fn scene_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Allocated reflection target size in pixels (always at least 1×1).
    pub fn target_size(&self) -> (u32, u32) {
        self.target_size
    }

    /// The reflection target view (`rgb` premultiplied, `a` coverage mask).
    pub fn target_view(&self) -> &wgpu::TextureView {
        &self.target_view
    }

    /// Replaces the ray-march tuning (sanitised).
    pub fn set_config(&mut self, config: SsrConfig) {
        self.config = config.sanitized();
    }

    pub fn config(&self) -> SsrConfig {
        self.config
    }

    /// `true` when the pass has a non-zero scene size.
    pub fn is_active(&self) -> bool {
        self.width > 0 && self.height > 0
    }

    /// Encodes the SSR ray-march pass. Returns the reflection target view, or
    /// `None` when the pass is disabled, has zero size, has zero steps or zero
    /// intensity.
    ///
    /// `hdr` and `depth` must be the scene's full-resolution colour and depth
    /// views. The target is cleared and fully rewritten each call. The bind
    /// group is created per call from the passed views (the pass stores a
    /// cloned device handle), so the caller can hand in a resized `PostSystem`
    /// without re-notifying the pass beyond [`Self::resize`].
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        cam: &SsrCamera,
        params: &SsrParams,
    ) -> Option<&wgpu::TextureView> {
        let params = params.sanitized();
        if !pass_should_run(&params, self.width, self.height) || !self.allocated {
            return None;
        }
        let cfg = self.config.sanitized();
        let frame = self.frame.fetch_add(1, Ordering::Relaxed);
        let uniforms = SsrUniforms::new(cam, &params, &cfg, frame, self.target_size);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ssr_bg"),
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
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ssr_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.target_view,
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
        Some(&self.target_view)
    }
}

/// Pure gate shared by [`SsrPass::encode`] and the unit tests.
fn pass_should_run(params: &SsrParams, width: u32, height: u32) -> bool {
    params.enabled && width > 0 && height > 0 && params.steps > 0 && params.intensity > 0.0
}

/// Reflection target dimensions for a scene size and resolution mode. Never
/// returns a zero dimension (wgpu forbids zero-sized textures).
pub fn target_dims(width: u32, height: u32, half_res: bool) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (1, 1);
    }
    if half_res {
        ((width / 2).max(1), (height / 2).max(1))
    } else {
        (width, height)
    }
}

fn create_target(
    device: &wgpu::Device,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ssr_target"),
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
        let target = Vec3::new(-50.0, 1.1, -14.8);
        let view = glam::camera::rh::view::look_at_mat4(pos, target, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(
            58f32.to_radians(),
            16.0 / 9.0,
            0.1,
            300.0,
        );
        SsrCamera::new(view, proj, pos, 0.1, 300.0)
    }

    #[test]
    fn ssr_wgsl_parses_and_validates() {
        // The pass prepends common.wgsl, so validate exactly that source.
        assert_wgsl_valid("ssr.wgsl", &format!("{COMMON_WGSL}\n{SSR_SHADER_SRC}"));
        // The body is also self-contained (no reliance on common.wgsl).
        assert_wgsl_valid("ssr.wgsl (standalone)", SSR_SHADER_SRC);
    }

    #[test]
    fn ssr_uniform_layout_matches_wgsl() {
        // 4 mat4x4 + 4 vec4 = 4 * 64 + 4 * 16 = 320 bytes, all 16-byte aligned.
        assert_eq!(std::mem::size_of::<SsrUniforms>(), 320);
        assert_eq!(std::mem::size_of::<SsrUniforms>() % 16, 0);
        let u = SsrUniforms::new(
            &test_camera(),
            &SsrParams {
                enabled: true,
                half_res: true,
                steps: 24,
                max_dist: 30.0,
                intensity: 1.5,
            },
            &SsrConfig::default(),
            7,
            (960, 540),
        );
        assert_eq!(u.cam_pos[3], 0.1);
        assert_eq!(
            u.params,
            [1.5, 30.0, DEFAULT_SSR_ROUGHNESS, DEFAULT_SSR_THICKNESS]
        );
        assert_eq!(u.params2[0], 24.0);
        assert_eq!(u.params2[1], DEFAULT_SSR_FADE);
        assert_eq!(u.params2[2], 7.0);
        assert_eq!(u.params2[3], 300.0);
        assert_eq!(u.target_size, [960.0, 540.0, 960.0, 540.0]);
        let bytes: &[u8] = bytemuck::bytes_of(&u);
        assert_eq!(bytes.len(), 320);
    }

    #[test]
    fn camera_inverses_are_finite_and_round_trip() {
        let cam = test_camera();
        for m in [cam.inv_view, cam.inv_proj] {
            for c in m.to_cols_array() {
                assert!(c.is_finite());
            }
        }
        let id_v = cam.view * cam.inv_view;
        let id_p = cam.proj * cam.inv_proj;
        for i in 0..4 {
            for j in 0..4 {
                let expected = if i == j { 1.0 } else { 0.0 };
                assert!((id_v.col(i)[j] - expected).abs() < 1e-4);
                assert!((id_p.col(i)[j] - expected).abs() < 1e-4);
            }
        }
        // Projection maps the near plane to z = 0 and the far plane to z = 1.
        let near_clip = cam.proj * glam::Vec4::new(0.0, 0.0, -cam.near, 1.0);
        let far_clip = cam.proj * glam::Vec4::new(0.0, 0.0, -cam.far, 1.0);
        assert!(near_clip.z / near_clip.w < 1e-4);
        assert!((far_clip.z / far_clip.w - 1.0).abs() < 1e-4);
    }

    #[test]
    fn camera_from_renderer_params_matches_new() {
        let pos = Vec3::new(1.0, 2.0, 3.0);
        let view = glam::camera::rh::view::look_at_mat4(pos, Vec3::ZERO, Vec3::Y);
        let proj =
            glam::camera::rh::proj::directx::perspective(60f32.to_radians(), 1.5, 0.2, 120.0);
        let params = crate::renderer::CameraParams { pos, view, proj };
        let a = SsrCamera::from_params(&params, 0.2, 120.0);
        let b = SsrCamera::new(view, proj, pos, 0.2, 120.0);
        assert_eq!(a, b);
    }

    #[test]
    fn config_sanitisation_clamps_and_replaces_non_finite() {
        assert_eq!(SsrConfig::default().sanitized(), SsrConfig::default());
        let c = SsrConfig {
            roughness: f32::NAN,
            thickness: -4.0,
            fade: 9.0,
        }
        .sanitized();
        assert_eq!(c.roughness, DEFAULT_SSR_ROUGHNESS);
        assert_eq!(c.thickness, 0.05);
        assert_eq!(c.fade, 0.5);
        let c = SsrConfig {
            roughness: 5.0,
            thickness: 1e9,
            fade: f32::INFINITY,
        }
        .sanitized();
        assert_eq!(c.roughness, 1.0);
        assert_eq!(c.thickness, 5.0);
        assert_eq!(c.fade, DEFAULT_SSR_FADE);
        // Default roughness sits in the wet/polished-ground window.
        assert!((0.10..=0.25).contains(&DEFAULT_SSR_ROUGHNESS));
    }

    #[test]
    fn pass_gate_requires_enabled_positive_size_steps_and_intensity() {
        let base = SsrParams {
            enabled: true,
            half_res: true,
            steps: 16,
            max_dist: 24.0,
            intensity: 1.0,
        };
        assert!(pass_should_run(&base, 1920, 1080));
        assert!(!pass_should_run(
            &SsrParams {
                enabled: false,
                ..base
            },
            1920,
            1080
        ));
        assert!(!pass_should_run(
            &SsrParams { steps: 0, ..base },
            1920,
            1080
        ));
        assert!(!pass_should_run(
            &SsrParams {
                intensity: 0.0,
                ..base
            },
            1920,
            1080
        ));
        assert!(!pass_should_run(&base, 0, 1080));
        assert!(!pass_should_run(&base, 1920, 0));
        // Negative intensity clamps to zero in sanitisation and also disables.
        let neg = SsrParams {
            intensity: -1.0,
            ..base
        }
        .sanitized();
        assert!(!pass_should_run(&neg, 1920, 1080));
    }

    #[test]
    fn target_dims_half_res_and_zero_handling() {
        assert_eq!(target_dims(1920, 1080, true), (960, 540));
        assert_eq!(target_dims(1920, 1080, false), (1920, 1080));
        // Odd sizes round down but never to zero.
        assert_eq!(target_dims(1919, 1079, true), (959, 539));
        assert_eq!(target_dims(1, 1, true), (1, 1));
        assert_eq!(target_dims(3, 2, true), (1, 1));
        // Zero dimensions are accepted but never produce a zero-sized texture.
        assert_eq!(target_dims(0, 1080, true), (1, 1));
        assert_eq!(target_dims(1920, 0, false), (1, 1));
        assert_eq!(target_dims(0, 0, true), (1, 1));
    }

    #[test]
    fn wetness_intensity_clamps_dry_sheen_and_ramps_smoothly() {
        let dry = ssr_wetness_intensity(0.0);
        let tiny = ssr_wetness_intensity(0.02);
        let damp = ssr_wetness_intensity(0.14);
        let rain = ssr_wetness_intensity(0.35);
        let wet = ssr_wetness_intensity(1.0);
        assert!(dry > 0.30 && dry <= 0.40);
        assert!(tiny >= dry && tiny <= 0.42);
        assert!(damp > tiny && damp < rain);
        assert!(rain < wet);
        assert_eq!(wet, 1.0);
        assert_eq!(ssr_wetness_intensity(f32::NAN), 0.36);
        assert_eq!(ssr_wetness_intensity(-1.0), 0.36);
        assert_eq!(ssr_wetness_intensity(2.0), 1.0);
    }
}
