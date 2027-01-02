//! v0.3.1 WS-P1C: projected decal pass.
//!
//! [`DecalPass`] is a self-contained full-screen deferred-projection decal
//! renderer (`assets/shaders/decal.wgsl`). It reads the scene depth buffer
//! owned by [`crate::post::PostSystem`], reconstructs the world-space position
//! of every pixel, tests up to [`MAX_DECALS_PER_PIXEL`] decals against their
//! oriented boxes (position, normal, tangent, size, rotation, projection depth
//! along the decal normal) and alpha-blends the atlas albedo into the HDR
//! scene target.
//!
//! # Integrator notes (I2)
//!
//! 1. Construct once after the atlas textures are uploaded
//!    (`assets/textures/decals/decal_atlas_albedo.png` as `Rgba8UnormSrgb`,
//!    `assets/textures/decals/decal_atlas_normal.png` as `Rgba8Unorm`):
//!    ```ignore
//!    let decal_pass = DecalPass::new(
//!        &ctx.device,
//!        wgpu::TextureFormat::Rgba16Float,
//!        albedo_view,
//!        normal_view,
//!        quality.decal_capacity,
//!    );
//!    ```
//!    Capacity `0` is valid: the pass allocates a 1-instance placeholder buffer
//!    and simply never draws. Capacity is clamped to [`MAX_DECAL_CAPACITY`].
//! 2. Upload the placement list once (or whenever it changes):
//!    `decal_pass.upload(&ctx.queue, &city_chunks::cq_decals());`
//!    Instances are sanitised and truncated to the pass capacity; the return
//!    value is the number actually written.
//! 3. After the forward opaque scene has written `post.hdr_view`/`post.depth_view`
//!    and before the viewmodel pass clears depth (and before bloom / the
//!    composite pass), encode the pass:
//!    ```ignore
//!    let cam = SsrCamera::from_params(&camera_params, NEAR, FAR);
//!    decal_pass.encode(
//!        &mut encoder,
//!        &queue,
//!        &post.hdr_view,
//!        &post.depth_view,
//!        &cam,
//!        quality.decal_enabled,
//!    );
//!    ```
//!    `encode` returns `false` (and encodes nothing) when `enabled` is false,
//!    when no instances are uploaded, or when the pass capacity is zero. It
//!    loads the existing HDR contents and blends into them with premultiplied
//!    alpha, so it must run after the scene colour is final for opaque
//!    geometry and before post-processing consumes the HDR target.
//! 4. Camera: reuse [`crate::ssr::SsrCamera`] (same `view`/`proj` convention as
//!    SSR/planar: right-handed, looking down `-Z`, DirectX depth `[0, 1]`).
//!    `SsrCamera::from_params(&camera_params, near, far)` derives the inverses
//!    the shader needs; pass the same near/far used to build `proj`.
//! 5. The shader is loaded here with `common.wgsl` prepended (same as
//!    [`crate::ssr::SsrPass`]); [`DECAL_SHADER_SRC`] is the raw body if the
//!    integrator prefers to own the shader module.
//!
//! # Performance notes
//!
//! * The per-pixel loop is bounded by `MAX_DECALS_PER_PIXEL` (24) regardless of
//!   the instance count; the shader breaks early once coverage reaches 0.995.
//! * Each candidate is rejected by a bounding sphere (`dot(rel, rel) > r²`)
//!   and a camera-distance test before the frame is built; only then are the
//!   oriented-box and depth tests evaluated.
//! * Two atlas taps per accepted decal, both `textureSampleLevel(..., 0.0)`
//!   (no derivatives needed inside the dynamic loop).
//! * The pass is one full-screen triangle (3 vertices) with one bind group per
//!   frame; no vertex/index buffers, no depth attachment.

use crate::features::DecalInstance;
use crate::ssr::SsrCamera;
use bytemuck::{Pod, Zeroable};

/// Hard cap on the number of decal instances the pass can hold.
pub const MAX_DECAL_CAPACITY: u32 = 4096;
/// Maximum number of decals evaluated per pixel in the shader loop.
pub const MAX_DECALS_PER_PIXEL: u32 = 24;
/// Default camera distance (metres) at which decals fade out completely.
pub const DEFAULT_DECAL_MAX_DISTANCE: f32 = 65.0;
/// Default HDR gain applied to the linear decal albedo before blending.
pub const DEFAULT_DECAL_GAIN: f32 = 1.35;
/// Default half-thickness (metres) of the projection band along the decal normal.
pub const DEFAULT_DECAL_DEPTH_TOLERANCE: f32 = 0.30;

/// Raw WGSL body of `assets/shaders/decal.wgsl` (expects `common.wgsl` prepended).
pub const DECAL_SHADER_SRC: &str = include_str!("../../../assets/shaders/decal.wgsl");

const COMMON_WGSL: &str = include_str!("../../../assets/shaders/common.wgsl");

/// Uniform tuning knobs for the decal pass.
///
/// `max_distance` is the distance fade horizon in metres, `gain` scales the
/// linear decal albedo into the HDR scene range and `depth_tolerance` is the
/// half-thickness of the oriented box along the decal normal (metres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DecalConfig {
    pub max_distance: f32,
    pub gain: f32,
    pub depth_tolerance: f32,
}

impl Default for DecalConfig {
    fn default() -> Self {
        Self {
            max_distance: DEFAULT_DECAL_MAX_DISTANCE,
            gain: DEFAULT_DECAL_GAIN,
            depth_tolerance: DEFAULT_DECAL_DEPTH_TOLERANCE,
        }
    }
}

impl DecalConfig {
    /// Replaces non-finite values with defaults and clamps into shader range.
    pub fn sanitized(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            max_distance: finite(self.max_distance, DEFAULT_DECAL_MAX_DISTANCE).clamp(2.0, 400.0),
            gain: finite(self.gain, DEFAULT_DECAL_GAIN).clamp(0.0, 4.0),
            depth_tolerance: finite(self.depth_tolerance, DEFAULT_DECAL_DEPTH_TOLERANCE)
                .clamp(0.02, 2.0),
        }
    }
}

/// GPU uniform block. Column-major `mat4x4<f32>` layout matching
/// `DecalUniforms` in `assets/shaders/decal.wgsl` (160 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct DecalUniforms {
    pub inv_view: [[f32; 4]; 4],
    pub inv_proj: [[f32; 4]; 4],
    /// `x = cam.x`, `y = cam.y`, `z = cam.z`, `w = near`.
    pub cam_pos: [f32; 4],
    /// `x = instance count`, `y = max distance`, `z = gain`, `w = depth tolerance`.
    pub params: [f32; 4],
}

impl DecalUniforms {
    /// Builds the uniform block from the shared camera, the uploaded instance
    /// count and the sanitised config.
    pub fn new(cam: &SsrCamera, count: u32, config: &DecalConfig) -> Self {
        let cfg = config.sanitized();
        Self {
            inv_view: cam.inv_view.to_cols_array_2d(),
            inv_proj: cam.inv_proj.to_cols_array_2d(),
            cam_pos: [cam.pos.x, cam.pos.y, cam.pos.z, cam.near],
            params: [
                count as f32,
                cfg.max_distance,
                cfg.gain,
                cfg.depth_tolerance,
            ],
        }
    }
}

/// Requested capacity clamped into the supported `0..=MAX_DECAL_CAPACITY` range.
pub fn effective_capacity(requested: u32) -> u32 {
    requested.min(MAX_DECAL_CAPACITY)
}

/// Number of instances actually written for a requested slice length and a
/// (already clamped) pass capacity.
pub fn upload_len(capacity: u32, requested: usize) -> usize {
    requested.min(capacity as usize)
}

/// GPU storage-buffer size (bytes) for the decal instance buffer.
///
/// When `enabled` is `false` (or `capacity == 0`), the pass keeps a single
/// 72-byte placeholder slot so `wgpu` bindings remain valid with minimal VRAM.
pub fn instance_buffer_size(capacity: u32, enabled: bool) -> u64 {
    let slots = if enabled {
        effective_capacity(capacity).max(1)
    } else {
        1
    };
    std::mem::size_of::<DecalInstance>() as u64 * u64::from(slots)
}

fn create_instance_buffer(device: &wgpu::Device, slots: u32) -> wgpu::Buffer {
    let instance_bytes = std::mem::size_of::<DecalInstance>() as u64;
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("decal_instances"),
        size: instance_bytes * u64::from(slots.max(1)),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Projected decal pass. See the module docs for integration steps.
///
/// The GPU instance buffer starts as a single 72-byte placeholder record and
/// only grows to `capacity` when enabled and given instances via
/// [`Self::upload`] / [`Self::set_enabled`]. Calling `set_enabled(queue, false)`
/// shrinks the GPU buffer back to the 1-slot placeholder.
pub struct DecalPass {
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    albedo_view: wgpu::TextureView,
    normal_view: wgpu::TextureView,
    capacity: u32,
    buf_capacity: u32,
    count: u32,
    enabled: bool,
    config: DecalConfig,
    scratch: Vec<DecalInstance>,
}

impl DecalPass {
    /// Creates the pipeline, bind group layout, uniform buffer, instance
    /// storage buffer and the fixed atlas bindings.
    ///
    /// `capacity` is clamped to [`MAX_DECAL_CAPACITY`]; a capacity of `0` is
    /// accepted (the instance buffer keeps one placeholder record and the pass
    /// stays inactive until recreated with a positive capacity).
    pub fn new(
        device: &wgpu::Device,
        hdr_format: wgpu::TextureFormat,
        atlas_albedo_view: wgpu::TextureView,
        atlas_normal_view: wgpu::TextureView,
        capacity: u32,
    ) -> Self {
        let capacity = effective_capacity(capacity);
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("decal_bgl"),
            entries: &[
                uniform_entry(0),
                storage_entry(1),
                tex2d_entry(2),
                tex2d_entry(3),
                depth_entry(4),
                sampler_entry(5),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("decal.wgsl"),
            source: wgpu::ShaderSource::Wgsl(format!("{COMMON_WGSL}\n{DECAL_SHADER_SRC}").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("decal_pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("decal"),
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
                    // Premultiplied alpha: shader returns (rgb * a, a).
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("decal_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("decal_uniforms"),
            size: std::mem::size_of::<DecalUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Start with a single placeholder record (72 bytes): wgpu forbids
        // zero-sized buffers and the shader binding must stay valid. The full
        // `capacity` storage buffer is allocated lazily on the first enabled
        // non-empty `upload` / `set_enabled(queue, true)`.
        let instance_buf = create_instance_buffer(device, 1);

        Self {
            device: device.clone(),
            pipeline,
            bgl,
            sampler,
            uniform_buf,
            instance_buf,
            albedo_view: atlas_albedo_view,
            normal_view: atlas_normal_view,
            capacity,
            buf_capacity: 1,
            count: 0,
            enabled: true,
            config: DecalConfig::default(),
            scratch: Vec::new(),
        }
    }

    fn ensure_instance_buffer(&mut self) {
        let target = self.capacity.max(1);
        if self.buf_capacity < target {
            self.instance_buf = create_instance_buffer(&self.device, target);
            self.buf_capacity = target;
        }
    }

    /// Toggles GPU storage-buffer residency for the decal pass.
    ///
    /// Disabling shrinks `instance_buf` back to a single 72-byte placeholder
    /// slot while retaining the sanitized CPU cache (`scratch`). Re-enabling
    /// reallocates `instance_buf` to `capacity` (when cached instances exist)
    /// and re-uploads them to `queue`.
    pub fn set_enabled(&mut self, queue: &wgpu::Queue, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if enabled {
            if self.capacity > 0 && !self.scratch.is_empty() {
                self.ensure_instance_buffer();
                queue.write_buffer(&self.instance_buf, 0, bytemuck::cast_slice(&self.scratch));
            }
        } else {
            self.instance_buf = create_instance_buffer(&self.device, 1);
            self.buf_capacity = 1;
        }
    }

    /// Whether the pass is enabled for GPU buffer residency and drawing.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Current GPU instance-buffer slot count (`1` while lazily deferred or disabled).
    pub fn allocated_capacity(&self) -> u32 {
        self.buf_capacity
    }

    /// Writes up to `capacity` sanitised instances to the GPU storage buffer
    /// (when enabled) and records the active count. Returns the number of
    /// instances written/cached.
    ///
    /// A zero capacity or an empty slice clears the active count without
    /// growing the GPU buffer. While disabled, instances are cached on the CPU
    /// so `set_enabled(queue, true)` can upload them without allocating GPU
    /// memory prematurely.
    pub fn upload(&mut self, queue: &wgpu::Queue, instances: &[DecalInstance]) -> u32 {
        let take = upload_len(self.capacity, instances.len());
        self.scratch.clear();
        if take > 0 {
            self.scratch
                .extend(instances[..take].iter().map(|d| d.sanitized()));
            if self.enabled {
                self.ensure_instance_buffer();
                queue.write_buffer(&self.instance_buf, 0, bytemuck::cast_slice(&self.scratch));
            }
        }
        self.count = take as u32;
        self.count
    }

    /// Clamped instance capacity of the pass.
    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// Number of instances currently active (last [`Self::upload`] write).
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Replaces the tuning knobs (sanitised).
    pub fn set_config(&mut self, config: DecalConfig) {
        self.config = config.sanitized();
    }

    pub fn config(&self) -> DecalConfig {
        self.config
    }

    /// `true` when `encode` would submit a draw for the current state.
    pub fn is_active(&self) -> bool {
        self.enabled && self.capacity > 0 && self.count > 0 && self.buf_capacity >= self.count
    }

    /// Encodes the full-screen deferred-projection decal pass into `hdr`,
    /// sampling `depth` for world reconstruction.
    ///
    /// Returns `false` when `enabled` is false, no instances are uploaded or
    /// the capacity is zero; otherwise returns `true` after submitting the
    /// full-screen triangle. The HDR target is loaded (not cleared) and blended
    /// with premultiplied alpha.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        cam: &SsrCamera,
        enabled: bool,
    ) -> bool {
        if !enabled || !self.is_active() {
            return false;
        }
        let uniforms = DecalUniforms::new(cam, self.count, &self.config);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("decal_bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.instance_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("decal_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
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
        true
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

fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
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
        let pos = Vec3::new(330.0, 1.75, 670.0);
        let target = Vec3::new(352.8, 1.2, 696.7);
        let view = glam::camera::rh::view::look_at_mat4(pos, target, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(
            58f32.to_radians(),
            16.0 / 9.0,
            0.1,
            400.0,
        );
        SsrCamera::new(view, proj, pos, 0.1, 400.0)
    }

    #[test]
    fn decal_wgsl_parses_and_validates() {
        // The pass prepends common.wgsl, so validate exactly that source.
        assert_wgsl_valid("decal.wgsl", &format!("{COMMON_WGSL}\n{DECAL_SHADER_SRC}"));
        // The body is also self-contained (no reliance on common.wgsl).
        assert_wgsl_valid("decal.wgsl (standalone)", DECAL_SHADER_SRC);
    }

    #[test]
    fn wgsl_loop_bound_matches_rust_constant() {
        assert!(
            DECAL_SHADER_SRC.contains(&format!(
                "MAX_DECALS_PER_PIXEL: u32 = {MAX_DECALS_PER_PIXEL}u"
            )),
            "shader per-pixel cap drifted from MAX_DECALS_PER_PIXEL"
        );
        assert!((16..=32).contains(&MAX_DECALS_PER_PIXEL));
    }

    #[test]
    fn decal_uniform_layout_matches_wgsl() {
        // 2 mat4x4 + 2 vec4 = 2 * 64 + 2 * 16 = 160 bytes, 16-byte aligned.
        assert_eq!(std::mem::size_of::<DecalUniforms>(), 160);
        assert_eq!(std::mem::size_of::<DecalUniforms>() % 16, 0);
        let cam = test_camera();
        let cfg = DecalConfig {
            max_distance: 80.0,
            gain: 1.5,
            depth_tolerance: 0.4,
        };
        let u = DecalUniforms::new(&cam, 17, &cfg);
        assert_eq!(u.inv_view, cam.inv_view.to_cols_array_2d());
        assert_eq!(u.inv_proj, cam.inv_proj.to_cols_array_2d());
        assert_eq!(u.cam_pos, [cam.pos.x, cam.pos.y, cam.pos.z, 0.1]);
        assert_eq!(u.params, [17.0, 80.0, 1.5, 0.4]);
        let bytes: &[u8] = bytemuck::bytes_of(&u);
        assert_eq!(bytes.len(), 160);
    }

    #[test]
    fn decal_instance_layout_matches_gpu_record() {
        // Tight 72-byte record matching the 18 scalar f32 fields of `DecalGpu`.
        assert_eq!(std::mem::size_of::<DecalInstance>(), 72);
        assert_eq!(std::mem::size_of::<DecalInstance>() % 4, 0);
        assert_eq!(std::mem::offset_of!(DecalInstance, pos), 0);
        assert_eq!(std::mem::offset_of!(DecalInstance, normal), 12);
        assert_eq!(std::mem::offset_of!(DecalInstance, tangent), 24);
        assert_eq!(std::mem::offset_of!(DecalInstance, size), 36);
        assert_eq!(std::mem::offset_of!(DecalInstance, atlas_rect), 44);
        assert_eq!(std::mem::offset_of!(DecalInstance, rotation), 60);
        assert_eq!(std::mem::offset_of!(DecalInstance, opacity), 64);
        assert_eq!(std::mem::offset_of!(DecalInstance, roughness), 68);
        // The WGSL record declares exactly 18 scalar f32 fields.
        let gpu_struct = DECAL_SHADER_SRC
            .split("struct DecalGpu {")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .expect("DecalGpu struct present");
        let fields = gpu_struct.matches(": f32").count();
        assert_eq!(fields, 18);
    }

    #[test]
    fn capacity_clamps_and_upload_truncates() {
        assert_eq!(effective_capacity(0), 0);
        assert_eq!(effective_capacity(1), 1);
        assert_eq!(effective_capacity(256), 256);
        assert_eq!(effective_capacity(MAX_DECAL_CAPACITY), MAX_DECAL_CAPACITY);
        assert_eq!(effective_capacity(u32::MAX), MAX_DECAL_CAPACITY);

        assert_eq!(upload_len(0, 0), 0);
        assert_eq!(upload_len(0, 50), 0);
        assert_eq!(upload_len(10, 0), 0);
        assert_eq!(upload_len(10, 4), 4);
        assert_eq!(upload_len(10, 10), 10);
        assert_eq!(upload_len(10, 25), 10);
        assert_eq!(
            upload_len(MAX_DECAL_CAPACITY, 10_000),
            MAX_DECAL_CAPACITY as usize
        );
    }

    #[test]
    fn instance_buffer_size_is_minimal_when_disabled() {
        let rec = std::mem::size_of::<DecalInstance>() as u64;
        assert_eq!(rec, 72);
        assert_eq!(instance_buffer_size(0, false), rec);
        assert_eq!(instance_buffer_size(256, false), rec);
        assert_eq!(instance_buffer_size(1600, false), rec);
        assert_eq!(instance_buffer_size(3400, false), rec);
        assert_eq!(instance_buffer_size(0, true), rec);
        assert_eq!(instance_buffer_size(1600, true), rec * 1600);
        assert_eq!(instance_buffer_size(3400, true), rec * 3400);
        assert_eq!(
            instance_buffer_size(u32::MAX, true),
            rec * u64::from(MAX_DECAL_CAPACITY)
        );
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
        // A world point projected and reconstructed through the uniform
        // matrices round-trips to the same world position.
        let world = Vec3::new(337.0, 0.04, 678.0);
        let clip = cam.proj * cam.view * world.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        let uv = [ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5];
        // DirectX-style projection: NDC z is already the [0, 1] depth value.
        let depth = ndc.z;
        let u = DecalUniforms::new(&cam, 1, &DecalConfig::default());
        let inv_proj = glam::Mat4::from_cols_array_2d(&u.inv_proj);
        let inv_view = glam::Mat4::from_cols_array_2d(&u.inv_view);
        let p = inv_proj * glam::Vec4::new(uv[0] * 2.0 - 1.0, 1.0 - uv[1] * 2.0, depth, 1.0);
        let view_pos = p.truncate() / p.w;
        let wp = inv_view * view_pos.extend(1.0);
        let reconstructed = wp.truncate() / wp.w;
        assert!(
            (reconstructed - world).length() < 2e-2,
            "world {world:?} reconstructed {reconstructed:?}"
        );
        // Every uniform component stays finite for a valid camera.
        for v in u
            .inv_view
            .iter()
            .flatten()
            .chain(u.inv_proj.iter().flatten())
            .chain(u.cam_pos.iter())
        {
            assert!(v.is_finite());
        }
    }

    #[test]
    fn config_sanitisation_clamps_and_replaces_non_finite() {
        assert_eq!(DecalConfig::default().sanitized(), DecalConfig::default());
        let c = DecalConfig {
            max_distance: f32::NAN,
            gain: 99.0,
            depth_tolerance: -1.0,
        }
        .sanitized();
        assert_eq!(c.max_distance, DEFAULT_DECAL_MAX_DISTANCE);
        assert_eq!(c.gain, 4.0);
        assert_eq!(c.depth_tolerance, 0.02);
        let c = DecalConfig {
            max_distance: 1.0,
            gain: f32::INFINITY,
            depth_tolerance: 50.0,
        }
        .sanitized();
        assert_eq!(c.max_distance, 2.0);
        assert_eq!(c.gain, DEFAULT_DECAL_GAIN);
        assert_eq!(c.depth_tolerance, 2.0);
        // Defaults sit in the sensible range.
        assert!((40.0..=120.0).contains(&DEFAULT_DECAL_MAX_DISTANCE));
        assert!((0.05..=0.5).contains(&DEFAULT_DECAL_DEPTH_TOLERANCE));
        assert!((1.0..=2.0).contains(&DEFAULT_DECAL_GAIN));
    }
}
