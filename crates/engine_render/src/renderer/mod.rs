use bytemuck::{Pod, Zeroable};
use engine_core::Aabb;
use glam::{Mat4, Vec3};
use std::path::Path;

use crate::context::RenderContext;
use crate::culling::{self, Frustum, InstanceDedup};
use crate::decal::DecalPass;
use crate::dof::DofCamera;
use crate::features::{
    DecalInstance, DofParams, LutParams, MotionBlurParams, PlanarParams, SsrParams, TaaParams,
};
use crate::flat::{
    FlatFrame, FlatOverlays, FlatRenderer, FlatScene, FlatStats, supports_target_format,
};
use crate::fx::FrameFx;
use crate::gi::{DynamicGiSystem, LocalLightGpu, PROBE_DIMS};
use crate::hud::Hud2d;
use crate::lighting::{AtmosphereSettings, DebugView, StreetEnvCard};
use crate::lod::{LOD1_DIVISIONS, LOD2_DIVISIONS, LodGroup, LodRegistry, simplify_cpu_mesh};
use crate::material::PbrMaterial;
use crate::mesh::{CpuMesh, GpuMesh, Vertex};
use crate::motion_blur::MotionBlurCamera;
use crate::pass_timer::PassTimers;
use crate::planar::{PlanarPass, mirror_camera, mirror_matrix};
use crate::post::PostSystem;
use crate::quality::{QualityChange, QualityPreset, QualitySettings};
use crate::shadow::{CSM_COUNT, ShadowCascadeSystem, ShadowCascadeUniform};
use crate::ssr::{SsrCamera, SsrPass};
use crate::streaming::{HIGH_RES_SIZE, HIGH_RES_SIZE_PERFORMANCE, TextureResidency};
use crate::taa::{TaaCamera, TaaPass};
use crate::volumetrics::{SMOKE_WORLD_SIZE, VolumetricSystem};
use crate::weather::WeatherSystem;

/// Near/far clip planes shared with the game camera projection (`app/render.rs`).
pub const CAMERA_NEAR: f32 = 0.08;
pub const CAMERA_FAR: f32 = 1200.0;
/// HDR scene format shared by the post targets and the P1 passes.
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Initial capacity of the growable instance buffer. A `10 x 6` chunk downtown
/// culls down to a few thousand instances, so the first growth is rare; the
/// buffer doubles whenever a frame exceeds it.
pub const INITIAL_INSTANCE_CAPACITY: usize = 16_384;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub view: [[f32; 4]; 4],
    pub cam_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub sky_zenith: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub flash_params: [f32; 4],
    pub post_params: [f32; 4],
    pub cascade_splits: [f32; 4],
    pub cascade_mats: [[[f32; 4]; 4]; 4],
    pub probe_grid_min: [f32; 4],
    pub probe_grid_dims: [u32; 4],
    pub smoke_bounds_min: [f32; 4],
    pub smoke_bounds_size: [f32; 4],
    pub player_shadow_a: [f32; 4],
    pub player_shadow_b: [f32; 4],
    pub player_foot_l: [f32; 4],
    pub player_foot_r: [f32; 4],
    pub laser_a: [f32; 4],
    pub laser_b: [f32; 4],
    pub spot_pos: [f32; 4],
    pub spot_dir: [f32; 4],
    pub spot_color: [f32; 4],
    pub weather: [f32; 4],
    pub quality0: [f32; 4],
    pub quality1: [f32; 4],
    pub csm_params: [f32; 4],
    /// Workstream I: mist band edges (m) + maximum mix.
    pub atmosphere: [f32; 4],
    /// Debug view code, spare, street-env strength, scene-grading enable.
    pub debug_params: [f32; 4],
    /// Baked local street environment (L0, L1x, L1y, L1z).
    pub street_env_sh: [[f32; 4]; 4],
    /// Time-of-day fog look: ground extinction, height falloff, HG phase g, sun gain.
    pub fog_params: [f32; 4],
    /// Warm sun-facing in-scatter rgb + ray-march distance cap (m).
    pub fog_color: [f32; 4],
    /// Cool shadow-side in-scatter rgb + near-field clarity.
    pub fog_shadow: [f32; 4],
    /// Grade preset: saturation, contrast, split strength, black lift.
    pub grade_params: [f32; 4],
    /// Grade preset shadow tint rgb + bloom gain.
    pub grade_shadows: [f32; 4],
    /// Grade preset highlight tint rgb + sun disk gain.
    pub grade_highlights: [f32; 4],
    /// Procedural cloud deck: coverage, softness, altitude scale, opacity.
    pub sky_cloud_a: [f32; 4],
    /// Cloud wind (xy), edge warmth, horizon haze band.
    pub sky_cloud_b: [f32; 4],
}

/// One entry of the world/shadow instance storage buffer. Read in the vertex
/// shader through `@builtin(instance_index)`, which replaces the old 4,096-slot
/// dynamic-uniform ring.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuInstanceData {
    pub model: [[f32; 4]; 4],
    pub tint_snow: [f32; 4],
}

/// Growable `STORAGE` instance buffer.
///
/// The buffer starts at [`INITIAL_INSTANCE_CAPACITY`] entries and doubles when a
/// frame needs more, so a city-scale draw list can never be silently truncated
/// the way the fixed 4,096-slot uniform ring used to be.
pub struct InstanceBuffer {
    pub buffer: wgpu::Buffer,
    pub capacity: usize,
}

impl InstanceBuffer {
    pub fn new(device: &wgpu::Device, label: &str, capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            buffer: Self::allocate(device, label, capacity),
            capacity,
        }
    }

    fn allocate(device: &wgpu::Device, label: &str, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (capacity * std::mem::size_of::<GpuInstanceData>()).max(16) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Uploads `data`, doubling the buffer until it fits. Returns `true` when the
    /// buffer was reallocated and the owner must rebuild its bind group.
    pub fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &[GpuInstanceData],
    ) -> bool {
        let mut grew = false;
        if data.len() > self.capacity {
            let mut capacity = self.capacity.max(1);
            while capacity < data.len() {
                capacity *= 2;
            }
            self.buffer = Self::allocate(device, "instance_ssbo", capacity);
            self.capacity = capacity;
            grew = true;
        }
        if !data.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(data));
        }
        grew
    }
}

/// A world draw that survived culling, with its LOD-resolved mesh.
#[derive(Clone, Copy, Debug)]
struct VisibleDraw {
    draw_index: usize,
    mesh_id: usize,
    material_id: usize,
    double_sided: bool,
    alpha: bool,
}

/// Maximal run of visible draws sharing `(mesh, material)`; drawn with one
/// `draw_indexed(0..index_count, 0, first_instance..last_instance)` call.
#[derive(Clone, Copy, Debug)]
struct DrawBatch {
    mesh_id: usize,
    material_id: usize,
    double_sided: bool,
    /// Alpha-blended batch: drawn after every opaque batch, depth writes off.
    alpha: bool,
    first_instance: u32,
    instance_count: u32,
}

/// One `(cascade, mesh, material)` run of shadow instances. Masked runs need the
/// material bind group for the alpha-cut depth variant.
#[derive(Clone, Copy, Debug)]
struct ShadowBatch {
    mesh_id: usize,
    material_id: usize,
    masked: bool,
    first_instance: u32,
    instance_count: u32,
}

pub struct DrawCmd {
    pub mesh_id: usize,
    pub material_id: usize,
    pub model: Mat4,
    pub tint: Vec3,
    pub snow_weight: f32,
    pub cast_shadow: bool,
}

pub struct CameraParams {
    pub pos: Vec3,
    pub view: Mat4,
    pub proj: Mat4,
}

/// Which render path a frame is drawn with.
///
/// `HdrPbr` runs the full game pipeline (CSM, GI, volumetrics, post) and is the
/// default. `FlatEditor` is the workstream F flat-lit editor path: selected only
/// through [`Renderer::request_flat_editor`], it replaces those passes instead of
/// adding to them, so the game path schedules no flat draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderPath {
    /// Full HDR PBR game path.
    #[default]
    HdrPbr,
    /// Flat-lit editor path; see [`crate::flat`].
    FlatEditor,
}

pub struct FrameParams {
    pub time: f32,
    pub dt: f32,
    pub flash_alpha: f32,
    pub damage_vignette: f32,
    pub indoor_factor: f32,
    pub bullet_time: f32,
    pub player_shadow: Option<(Vec3, Vec3, Vec3, Vec3, f32)>,
    /// Flashlight, laser sight and night-ops view mode for this frame.
    pub fx: FrameFx,
}

/// Cheap CPU-side counters for `--stats` output and profiling.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub world_draws: usize,
    pub visible_draws: usize,
    pub shadow_draws: usize,
    pub viewmodel_draws: usize,
    /// Triangles submitted by the visible world draws, after LOD/HLOD resolve.
    pub frame_tris: usize,
    /// Triangles submitted across every active shadow cascade.
    pub shadow_tris: usize,
    /// Instanced world batches actually issued (`draw_indexed` calls).
    pub draw_batches: usize,
    /// Instanced shadow batches issued across every cascade.
    pub shadow_batches: usize,
    /// CPU time spent building this frame's draw list: visibility, LOD resolve,
    /// sort, instance fill and batch grouping. Excludes GPU work.
    pub cull_ms: f32,
}

pub struct Renderer {
    pub ctx: RenderContext,
    pub meshes: Vec<GpuMesh>,
    pub materials: Vec<PbrMaterial>,
    pub mat_layout: wgpu::BindGroupLayout,
    pub linear_sampler: wgpu::Sampler,
    pub frame_buf: wgpu::Buffer,
    pub instance_layout: wgpu::BindGroupLayout,
    pub instances: InstanceBuffer,
    pub instance_bg: wgpu::BindGroup,
    /// Mesh LOD ladders, keyed by `mesh_id` (never stored on `DrawCmd`).
    pub lods: LodRegistry,
    /// Proximity texture residency (128² low mips + streamed high-res sets).
    pub residency: TextureResidency,
    pub global_bgl: wgpu::BindGroupLayout,
    pub global_bg: wgpu::BindGroup,
    pub sky_bg: wgpu::BindGroup,
    pub sky_pipeline: wgpu::RenderPipeline,
    pub steam_buf: wgpu::Buffer,
    pub steam_bg: wgpu::BindGroup,
    pub steam_pipeline: wgpu::RenderPipeline,
    pub steam_vent_count: u32,
    pub pbr_pipeline: wgpu::RenderPipeline,
    pub pbr_pipeline_double_sided: wgpu::RenderPipeline,
    /// Alpha-blended glass: double sided, depth-tested, no depth writes, drawn
    /// after the opaque batches.
    pub pbr_pipeline_alpha: wgpu::RenderPipeline,
    pub laser_beam_pipeline: wgpu::RenderPipeline,
    pub laser_impact_pipeline: wgpu::RenderPipeline,
    pub fx_bg: wgpu::BindGroup,
    pub shadows: ShadowCascadeSystem,
    pub gi: DynamicGiSystem,
    pub volumetrics: VolumetricSystem,
    pub weather: WeatherSystem,
    pub post: PostSystem,
    pub hud: Hud2d,
    pub stats: FrameStats,
    /// Live quality settings (clamped preset values).
    pub quality: QualitySettings,
    /// Preset currently mapped into `quality`.
    pub quality_preset: QualityPreset,
    /// Internal render resolution; may be below `ctx.size` for render scaling.
    pub render_size: (u32, u32),
    /// Selected render path. Defaults to `RenderPath::HdrPbr`; only an editor
    /// entry point should switch it through [`Self::request_flat_editor`].
    pub render_path: RenderPath,
    /// Atmospheric mist bands; defaults reproduce the previous single ramp.
    pub atmosphere: AtmosphereSettings,
    /// Active diagnostic view; `Off` in every normal run.
    pub debug_view: DebugView,
    /// District colour grading. Disable it for non-HK scenes; night-ops optics
    /// skip grading in the shader regardless of this flag.
    pub scene_grading: bool,
    /// Baked street environment card, already projected to L0+L1.
    street_env_sh: [[f32; 4]; 4],
    /// 0.0 when no card is assigned (analytic sky fallback).
    street_env_strength: f32,
    /// Flat editor path, present only when the surface format is supported.
    pub flat: Option<FlatRenderer>,
    /// Editor overlays consumed only by the flat path; empty by default.
    pub flat_overlays: FlatOverlays,
    visible_draws: Vec<VisibleDraw>,
    draw_batches: Vec<DrawBatch>,
    shadow_batches: Vec<ShadowBatch>,
    shadow_batch_range: [(u32, u32); CSM_COUNT],
    /// `(draw index, resolved mesh id)` per active cascade, sorted by mesh.
    cascade_draw_indices: [Vec<(usize, usize)>; CSM_COUNT],
    visible_dedup: InstanceDedup,
    shadow_dedup: InstanceDedup,
    instance_scratch: Vec<GpuInstanceData>,
    shadow_instances: Vec<GpuInstanceData>,
    /// Opt-in GPU pass timings (`--pass-costs`); inert unless the device has
    /// `TIMESTAMP_QUERY`, so a normal run allocates nothing.
    pub pass_timers: PassTimers,
    /// v0.3.1 P1A: half-res screen-space reflections.
    pub ssr: SsrPass,
    /// v0.3.1 P1A: mirrored-camera planar reflection fallback.
    pub planar: PlanarPass,
    /// v0.3.1 P1B: temporal anti-aliasing resolve (disabled by default).
    pub taa: TaaPass,
    /// v0.3.1 P1C: projected decal pass.
    pub decal: DecalPass,
    /// Atlas textures kept alive for `decal`'s fixed bindings. Placeholder
    /// 1x1 textures until the decal layer is first enabled (F7).
    decal_atlas_albedo: wgpu::Texture,
    decal_atlas_normal: wgpu::Texture,
    /// True once the PNG atlases have been uploaded (lazy, F7).
    decal_atlas_loaded: bool,
    /// Last capture-determinism state pushed to `PostSystem` (avoids resetting
    /// the exposure pass every frame).
    capture_deterministic: bool,
    /// Depth target for the mirrored planar scene render.
    planar_depth_tex: wgpu::Texture,
    planar_depth_view: wgpu::TextureView,
    /// Frame uniform copy + bind groups for the mirrored planar render.
    planar_frame_buf: wgpu::Buffer,
    planar_global_bg: wgpu::BindGroup,
    planar_sky_bg: wgpu::BindGroup,
    /// Front-face-culled PBR variant: mirroring flips winding.
    pbr_pipeline_mirrored: wgpu::RenderPipeline,
    /// TAA jitter sample index (incremented while TAA is enabled).
    pub taa_frame_index: u32,
    /// Previous frame's view-projection for TAA reprojection.
    pub prev_view_proj: Mat4,
    /// World-space Y of the planar reflection mirror plane (CQ plaza deck).
    pub planar_plane_y: f32,
    /// True once the map's decal instances have been uploaded.
    pub decals_uploaded: bool,
}

impl Renderer {
    pub fn new(ctx: RenderContext) -> Self {
        Self::new_with_quality(ctx, QualityPreset::Standard)
    }

    pub fn new_with_quality(ctx: RenderContext, preset: QualityPreset) -> Self {
        let mut quality = preset.settings().clamped();
        crate::quality::apply_feature_overrides(&mut quality);
        let render_size = quality.render_size(ctx.size.0, ctx.size.1);
        // Anisotropic filtering is left at 1x: lavapipe/llvmpipe (used by our software
        // screenshot path) corrupts saturated materials with aniso > 1, and the CPU mip
        // chain below already removes most grazing-angle aliasing.
        let linear_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_wrap"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 1,
            ..Default::default()
        });

        let frame_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame_u"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // The material layout is built before the shadow system: the masked CSM
        // variant binds it at group 1 to sample the leaf cutout alpha.
        let mat_layout = PbrMaterial::bind_group_layout(&ctx.device);
        let shadows =
            ShadowCascadeSystem::new(&ctx, quality.csm_resolution, &mat_layout, &linear_sampler);
        let gi = DynamicGiSystem::new(&ctx.device);
        let weather = WeatherSystem::new(&ctx, &frame_buf, &linear_sampler);
        let residency =
            TextureResidency::new(quality.high_res_tex_radius, high_res_size_for(preset));

        let global_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pbr_global_bgl"),
                entries: &[
                    bgl_uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                    bgl_ssbo(1, wgpu::ShaderStages::FRAGMENT),
                    bgl_ssbo(2, wgpu::ShaderStages::FRAGMENT),
                    bgl_depth_array(3),
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let global_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr_global_bg"),
            layout: &global_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: gi.lights_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: gi.probe_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&shadows.array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&shadows.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&weather.roof_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&linear_sampler),
                },
            ],
        });

        let instance_layout =
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("instance_bgl"),
                    entries: &[wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<
                                GpuInstanceData,
                            >()
                                as u64),
                        },
                        count: None,
                    }],
                });
        let instances =
            InstanceBuffer::new(&ctx.device, "instance_ssbo", INITIAL_INSTANCE_CAPACITY);
        let instance_bg = instance_bind_group(&ctx.device, &instance_layout, &instances.buffer);

        let pbr_shader = ctx.load_shader_with_common(
            "pbr_shader",
            include_str!("../../../../assets/shaders/pbr.wgsl"),
        );
        let pbr_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("pbr_pl"),
                bind_group_layouts: &[Some(&global_bgl), Some(&mat_layout), Some(&instance_layout)],
                immediate_size: 0,
            });
        let pbr_pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("pbr_pipeline"),
                layout: Some(&pbr_pl),
                vertex: wgpu::VertexState {
                    module: &pbr_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(Vertex::layout())],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &pbr_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            });

        let pbr_pipeline_double_sided =
            ctx.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("pbr_pipeline_double_sided"),
                    layout: Some(&pbr_pl),
                    vertex: wgpu::VertexState {
                        module: &pbr_shader,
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
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &pbr_shader,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rgba16Float,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                });

        let pbr_pipeline_alpha =
            ctx.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("pbr_pipeline_alpha"),
                    layout: Some(&pbr_pl),
                    vertex: wgpu::VertexState {
                        module: &pbr_shader,
                        entry_point: Some("vs_main"),
                        buffers: &[Some(Vertex::layout())],
                        compilation_options: Default::default(),
                    },
                    // Glass is seen from both sides; culling would drop the far wall
                    // of the cylinder when the camera stands inside it.
                    primitive: wgpu::PrimitiveState {
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        // Tested against the opaque interior, never occluding it.
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &pbr_shader,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rgba16Float,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                });

        // v0.3.1 P1A: planar reflection render. The mirror matrix flips winding,
        // so this variant culls front faces (the mirror of the normal back-face
        // cull). Double-sided geometry still uses `pbr_pipeline_double_sided`.
        let pbr_pipeline_mirrored =
            ctx.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("pbr_pipeline_mirrored"),
                    layout: Some(&pbr_pl),
                    vertex: wgpu::VertexState {
                        module: &pbr_shader,
                        entry_point: Some("vs_main"),
                        buffers: &[Some(Vertex::layout())],
                        compilation_options: Default::default(),
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: Some(wgpu::Face::Front),
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &pbr_shader,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rgba16Float,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                });

        let sky_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("sky_bgl"),
                entries: &[bgl_uniform(0, wgpu::ShaderStages::FRAGMENT)],
            });
        let sky_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky_bg"),
            layout: &sky_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buf.as_entire_binding(),
            }],
        });
        let sky_shader = ctx.load_shader_with_common(
            "sky_shader",
            include_str!("../../../../assets/shaders/sky.wgsl"),
        );
        let sky_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("sky_pl"),
                bind_group_layouts: &[Some(&sky_bgl)],
                immediate_size: 0,
            });
        let sky_pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("sky_pipeline"),
                layout: Some(&sky_pl),
                vertex: wgpu::VertexState {
                    module: &sky_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &sky_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            });

        // Tactical laser: additive billboard beam + impact dot, depth-tested against the
        // opaque world so the sight terminates on the first surface.
        let laser_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("laser_bgl"),
                entries: &[bgl_uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
            });
        let fx_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx_bg"),
            layout: &laser_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buf.as_entire_binding(),
            }],
        });
        let laser_shader = ctx.load_shader_with_common(
            "laser_beam",
            include_str!("../../../../assets/shaders/laser_beam.wgsl"),
        );
        let laser_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("laser_pl"),
                bind_group_layouts: &[Some(&laser_bgl)],
                immediate_size: 0,
            });
        let make_laser_pipeline = |label: &str, vs: &str, fs: &str| {
            ctx.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&laser_pl),
                    vertex: wgpu::VertexState {
                        module: &laser_shader,
                        entry_point: Some(vs),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    primitive: wgpu::PrimitiveState {
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &laser_shader,
                        entry_point: Some(fs),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: wgpu::TextureFormat::Rgba16Float,
                            blend: Some(wgpu::BlendState {
                                color: wgpu::BlendComponent {
                                    src_factor: wgpu::BlendFactor::One,
                                    dst_factor: wgpu::BlendFactor::One,
                                    operation: wgpu::BlendOperation::Add,
                                },
                                alpha: wgpu::BlendComponent::REPLACE,
                            }),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                })
        };
        let laser_beam_pipeline = make_laser_pipeline("laser_beam", "vs_main", "fs_main");
        let laser_impact_pipeline = make_laser_pipeline("laser_impact", "vs_impact", "fs_impact");

        let steam_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("steam_vents_ssbo"),
            size: (16 * std::mem::size_of::<[f32; 4]>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let steam_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("steam_bgl"),
                entries: &[
                    bgl_uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                    bgl_ssbo(1, wgpu::ShaderStages::VERTEX),
                ],
            });
        let steam_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("steam_bg"),
            layout: &steam_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: steam_buf.as_entire_binding(),
                },
            ],
        });
        let steam_shader = ctx.load_shader_with_common(
            "steam_plumes",
            include_str!("../../../../assets/shaders/steam_plumes.wgsl"),
        );
        let steam_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("steam_pl"),
                bind_group_layouts: &[Some(&steam_bgl)],
                immediate_size: 0,
            });
        let steam_pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("steam_pipeline"),
                layout: Some(&steam_pl),
                vertex: wgpu::VertexState {
                    module: &steam_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &steam_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            });

        // Temporary dummy post/volumetrics ordering: create post first to get depth_view
        let dummy_vol_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dummy_vol"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let dummy_vol_view = dummy_vol_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut post = PostSystem::new(
            &ctx,
            &frame_buf,
            &dummy_vol_view,
            &linear_sampler,
            render_size,
            &quality,
        );
        let mut volumetrics = VolumetricSystem::new(
            &ctx,
            &frame_buf,
            &gi.lights_buf,
            &post.depth_view,
            &shadows.array_view,
            &shadows.sampler,
            &linear_sampler,
        );
        if render_size != ctx.size {
            volumetrics.resize(
                &ctx.device,
                render_size.0,
                render_size.1,
                &frame_buf,
                &gi.lights_buf,
                &post.depth_view,
                &shadows.array_view,
                &shadows.sampler,
                &linear_sampler,
            );
        }
        post.rebuild_bind_group(
            &ctx.device,
            &frame_buf,
            &volumetrics.target_view,
            &linear_sampler,
        );
        let hud = Hud2d::new(&ctx);
        let mut weather = weather;
        weather.particle_fraction = quality.particle_fraction;

        let flat = supports_target_format(ctx.config.format)
            .then(|| FlatRenderer::new(&ctx.device, ctx.config.format));
        if flat.is_none() {
            println!(
                "[render] flat editor path unavailable for surface format {:?}",
                ctx.config.format
            );
        }
        let pass_timers = PassTimers::new(
            &ctx.device,
            ctx.device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY),
        );

        // v0.3.1 Wave-2 (I2) P1 passes: SSR, planar fallback, TAA, decals.
        let ssr = {
            let mut ssr = SsrPass::new(&ctx.device, HDR_FORMAT, render_size.0, render_size.1);
            ssr.set_half_res(&ctx.device, quality.ssr_half_res);
            ssr
        };
        let planar = PlanarPass::new(
            &ctx.device,
            HDR_FORMAT,
            render_size.0,
            render_size.1,
            quality.planar_res_scale,
        );
        let taa = TaaPass::new(&ctx.device, HDR_FORMAT, render_size.0, render_size.1);
        // F7: decal atlases stay as 1x1 neutral placeholders until the decal
        // layer is first enabled (`ensure_decal_atlas`), so Performance never
        // decodes or uploads the two 1024+/2048 PNGs.
        let (decal_atlas_albedo, decal_albedo_view) =
            create_solid_texture(&ctx.device, &ctx.queue, "decal_atlas_placeholder", true);
        let (decal_atlas_normal, decal_normal_view) =
            create_solid_texture(&ctx.device, &ctx.queue, "decal_atlas_placeholder", false);
        let decal = DecalPass::new(
            &ctx.device,
            HDR_FORMAT,
            decal_albedo_view,
            decal_normal_view,
            quality.decal_capacity,
        );
        let planar_depth_dims = if quality.planar_reflections {
            planar.planar_size()
        } else {
            (1, 1)
        };
        let (planar_depth_tex, planar_depth_view) =
            create_planar_depth(&ctx.device, planar_depth_dims);
        let planar_frame_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("planar_frame_u"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let planar_global_bg = make_global_bind_group(
            &ctx.device,
            &global_bgl,
            &planar_frame_buf,
            &gi,
            &shadows,
            &weather,
            &linear_sampler,
        );
        let planar_sky_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("planar_sky_bg"),
            layout: &sky_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: planar_frame_buf.as_entire_binding(),
            }],
        });

        Self {
            ctx,
            meshes: Vec::new(),
            materials: Vec::new(),
            mat_layout,
            linear_sampler,
            frame_buf,
            instance_layout,
            instances,
            instance_bg,
            lods: LodRegistry::new(),
            residency,
            global_bgl,
            global_bg,
            sky_bg,
            sky_pipeline,
            steam_buf,
            steam_bg,
            steam_pipeline,
            steam_vent_count: 0,
            pbr_pipeline,
            pbr_pipeline_double_sided,
            pbr_pipeline_alpha,
            laser_beam_pipeline,
            laser_impact_pipeline,
            fx_bg,
            shadows,
            gi,
            volumetrics,
            weather,
            post,
            hud,
            stats: FrameStats::default(),
            quality,
            quality_preset: preset,
            render_size,
            render_path: RenderPath::default(),
            atmosphere: AtmosphereSettings::SUNSET_CBD,
            debug_view: DebugView::Off,
            scene_grading: true,
            street_env_sh: [[0.0; 4]; 4],
            street_env_strength: 0.0,
            flat,
            flat_overlays: FlatOverlays::default(),
            visible_draws: Vec::with_capacity(512),
            draw_batches: Vec::with_capacity(256),
            shadow_batches: Vec::with_capacity(256),
            shadow_batch_range: [(0, 0); CSM_COUNT],
            cascade_draw_indices: std::array::from_fn(|_| Vec::with_capacity(512)),
            visible_dedup: InstanceDedup::new(),
            shadow_dedup: InstanceDedup::new(),
            instance_scratch: Vec::with_capacity(1024),
            shadow_instances: Vec::with_capacity(1024),
            pass_timers,
            ssr,
            planar,
            taa,
            decal,
            decal_atlas_albedo,
            decal_atlas_normal,
            decal_atlas_loaded: false,
            capture_deterministic: false,
            planar_depth_tex,
            planar_depth_view,
            planar_frame_buf,
            planar_global_bg,
            planar_sky_bg,
            pbr_pipeline_mirrored,
            taa_frame_index: 0,
            prev_view_proj: Mat4::IDENTITY,
            planar_plane_y: 0.0,
            decals_uploaded: false,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.ctx.resize(width, height);
        if let Some(flat) = self.flat.as_mut() {
            flat.invalidate_target();
        }
        self.render_size = self.quality.render_size(self.ctx.size.0, self.ctx.size.1);
        let (w, h) = self.render_size;
        self.post.resize(
            &self.ctx.device,
            w,
            h,
            &self.frame_buf,
            &self.volumetrics.target_view,
            &self.linear_sampler,
        );
        self.volumetrics.resize(
            &self.ctx.device,
            w,
            h,
            &self.frame_buf,
            &self.gi.lights_buf,
            &self.post.depth_view,
            &self.shadows.array_view,
            &self.shadows.sampler,
            &self.linear_sampler,
        );
        self.post.rebuild_bind_group(
            &self.ctx.device,
            &self.frame_buf,
            &self.volumetrics.target_view,
            &self.linear_sampler,
        );
        // v0.3.1 P1: keep the reflection/TAA targets in step with the scene size.
        self.ssr.resize(&self.ctx.device, w, h);
        self.planar.resize(&self.ctx.device, w, h);
        self.taa.resize(&self.ctx.device, w, h);
        // DOF / motion blur passes cache the scene view size; drop them so the
        // next enabled frame rebuilds them at the new render size.
        self.post.dof_pass = None;
        self.post.motion_blur_pass = None;
        self.sync_planar_depth();
        self.taa_frame_index = 0;
    }

    /// Applies a quality preset without restarting: rebuilds only the GPU
    /// resources whose shape changed and updates the data-driven uniforms.
    pub fn apply_quality(&mut self, preset: QualityPreset) {
        let mut next = preset.settings().clamped();
        crate::quality::apply_feature_overrides(&mut next);
        if preset == self.quality_preset && next == self.quality {
            return;
        }
        let change: QualityChange = self.quality.change_to(&next);
        let old_render_size = self.render_size;
        let shadows_changed = if change.shadows {
            self.shadows
                .apply_quality(&self.ctx.device, next.csm_resolution)
        } else {
            false
        };

        let old_quality = self.quality;
        self.quality = next;
        self.quality_preset = preset;
        self.render_size = next.render_size(self.ctx.size.0, self.ctx.size.1);
        // v0.3.1 P1: resize/retune the reflection, TAA and decal resources.
        if self.render_size != old_render_size {
            let (w, h) = self.render_size;
            self.ssr.resize(&self.ctx.device, w, h);
            self.planar.resize(&self.ctx.device, w, h);
            self.taa.resize(&self.ctx.device, w, h);
            self.post.dof_pass = None;
            self.post.motion_blur_pass = None;
            self.taa_frame_index = 0;
        }
        if change.features || self.render_size != old_render_size {
            self.ssr.set_half_res(&self.ctx.device, next.ssr_half_res);
            self.ssr.set_enabled(&self.ctx.device, next.ssr_enabled);
            self.planar
                .set_res_scale(&self.ctx.device, next.planar_res_scale);
            self.planar
                .set_enabled(&self.ctx.device, next.planar_reflections);
            self.sync_planar_depth();
        }
        if next.decal_capacity != old_quality.decal_capacity {
            self.decal = DecalPass::new(
                &self.ctx.device,
                HDR_FORMAT,
                self.decal_atlas_albedo
                    .create_view(&wgpu::TextureViewDescriptor::default()),
                self.decal_atlas_normal
                    .create_view(&wgpu::TextureViewDescriptor::default()),
                next.decal_capacity,
            );
            // The recreated pass starts empty; the game re-uploads next frame.
            self.decals_uploaded = false;
        }
        if next.taa_enabled != old_quality.taa_enabled {
            self.taa.reset_history();
            self.taa_frame_index = 0;
            if !next.taa_enabled {
                // F2: free the 2x full-res history targets while TAA is off.
                self.taa.release_history();
            }
        }
        // F7: load the decal atlases lazily on the first preset that enables them.
        if next.decal_enabled && !self.decal_atlas_loaded {
            self.ensure_decal_atlas();
        }
        // F7: free the lazy DOF / motion-blur targets while their feature is off.
        if !next.dof_enabled {
            self.post.dof_pass = None;
        }
        if !next.motion_blur_enabled {
            self.post.motion_blur_pass = None;
        }
        // TAA replaces FXAA; RCAS stays on in the grade pass.
        self.post.fxaa_enabled = next.fxaa && !next.taa_enabled;
        if change.post || self.render_size != old_render_size {
            self.post.apply_quality(
                &self.ctx.device,
                self.render_size,
                &self.frame_buf,
                &self.volumetrics.target_view,
                &self.linear_sampler,
                &next,
            );
            self.post.fxaa_enabled = next.fxaa && !next.taa_enabled;
        }
        if change.volumetrics || self.render_size != old_render_size || shadows_changed {
            self.volumetrics.resize(
                &self.ctx.device,
                self.render_size.0,
                self.render_size.1,
                &self.frame_buf,
                &self.gi.lights_buf,
                &self.post.depth_view,
                &self.shadows.array_view,
                &self.shadows.sampler,
                &self.linear_sampler,
            );
        }
        if change.weather {
            self.weather.particle_fraction = next.particle_fraction;
        }
        if shadows_changed {
            self.rebuild_global_bind_group();
        }
        self.residency
            .set_quality(next.high_res_tex_radius, high_res_size_for(preset));
        self.post.rebuild_bind_group(
            &self.ctx.device,
            &self.frame_buf,
            &self.volumetrics.target_view,
            &self.linear_sampler,
        );
        println!(
            "[quality] preset={} render={}x{} csm={}x{} pcf={} gtao={} bloom_mips={} vol_steps={} particles={:.0}% debris_cap={}",
            preset.label(),
            self.render_size.0,
            self.render_size.1,
            next.csm_cascades,
            next.csm_resolution,
            next.csm_pcf_taps,
            if next.gtao_enabled { "on" } else { "off" },
            next.bloom_mips,
            next.volumetric_steps,
            next.particle_fraction * 100.0,
            next.debris_cap,
        );
    }

    /// Rebuilds the PBR global bind group after the shadow texture views changed.
    fn rebuild_global_bind_group(&mut self) {
        self.global_bg = self
            .ctx
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("pbr_global_bg"),
                layout: &self.global_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.frame_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.gi.lights_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.gi.probe_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&self.shadows.array_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.shadows.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&self.weather.roof_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                    },
                ],
            });
        self.planar_global_bg = make_global_bind_group(
            &self.ctx.device,
            &self.global_bgl,
            &self.planar_frame_buf,
            &self.gi,
            &self.shadows,
            &self.weather,
            &self.linear_sampler,
        );
    }

    /// Uploads decal instances into the decal pass (truncated to capacity).
    /// Returns the number of instances written.
    pub fn set_decals(&mut self, decals: &[DecalInstance]) -> u32 {
        let written = self.decal.upload(&self.ctx.queue, decals);
        self.decals_uploaded = true;
        written
    }

    /// Discards the TAA history (map switch / camera cut).
    pub fn reset_taa_history(&mut self) {
        self.taa.reset_history();
        self.taa_frame_index = 0;
        self.prev_view_proj = Mat4::IDENTITY;
    }

    /// Recreates the mirrored-render depth target to match the planar size.
    /// F7: a 1x1 placeholder while planar reflections are disabled.
    fn sync_planar_depth(&mut self) {
        let (w, h) = if self.quality.planar_reflections {
            self.planar.planar_size()
        } else {
            (1, 1)
        };
        let cur = self.planar_depth_tex.size();
        if cur.width == w && cur.height == h {
            return;
        }
        let (tex, view) = create_planar_depth(&self.ctx.device, (w, h));
        self.planar_depth_tex = tex;
        self.planar_depth_view = view;
    }

    /// F7: uploads the decal atlas PNGs on first enable and rebinds the decal
    /// pass. The game re-uploads its decal instances on the next frame because
    /// the recreated pass starts empty.
    fn ensure_decal_atlas(&mut self) {
        if self.decal_atlas_loaded {
            return;
        }
        let (albedo_tex, albedo_view) = load_decal_atlas(
            &self.ctx.device,
            &self.ctx.queue,
            "decal_atlas_albedo.png",
            true,
        );
        let (normal_tex, normal_view) = load_decal_atlas(
            &self.ctx.device,
            &self.ctx.queue,
            "decal_atlas_normal.png",
            false,
        );
        self.decal_atlas_albedo = albedo_tex;
        self.decal_atlas_normal = normal_tex;
        self.decal = DecalPass::new(
            &self.ctx.device,
            HDR_FORMAT,
            albedo_view,
            normal_view,
            self.quality.decal_capacity,
        );
        self.decal_atlas_loaded = true;
        self.decals_uploaded = false;
    }

    pub fn render_size(&self) -> (u32, u32) {
        self.render_size
    }

    /// Selects the flat editor path. This is the only entry point an editor
    /// front end needs: with `enabled == false` (or when the surface format is
    /// unsupported) the frame is drawn by the unchanged `HdrPbr` path and the
    /// flat renderer schedules zero draws.
    pub fn request_flat_editor(&mut self, enabled: bool) {
        self.render_path = if enabled && self.flat.is_some() {
            RenderPath::FlatEditor
        } else {
            RenderPath::HdrPbr
        };
    }

    /// True when the next frame will be drawn by the flat editor path.
    pub fn flat_editor_active(&self) -> bool {
        self.render_path == RenderPath::FlatEditor && self.flat.is_some()
    }

    /// Replaces the editor overlays. Ignored by the `HdrPbr` path.
    pub fn set_flat_overlays(&mut self, overlays: FlatOverlays) {
        self.flat_overlays = overlays;
    }

    /// Mutable access to the editor overlays for a front end that updates them
    /// incrementally.
    pub fn flat_overlays_mut(&mut self) -> &mut FlatOverlays {
        &mut self.flat_overlays
    }

    /// Pins the eye exposure for before/after captures, or `None` to resume the
    /// adaptive iris. A dry/rain or sign/doorway comparison must hold exposure
    /// fixed, otherwise the tonemap difference is mistaken for a lighting change.
    pub fn set_exposure_lock(&mut self, exposure: Option<f32>) {
        self.post.set_exposure_lock(exposure);
    }

    pub fn exposure_lock(&self) -> Option<f32> {
        self.post.exposure_lock
    }

    /// Toggles the 90s arcade pixel path (`--retro` / F7). The scene keeps its
    /// full PBR/texture set; only the display chain becomes a point-sampled
    /// 480x270 frame with 256 colours, Bayer dither and nearest upscale.
    pub fn set_retro(&mut self, enabled: bool) {
        self.post.set_retro(enabled);
    }

    pub fn retro_enabled(&self) -> bool {
        self.post.retro_enabled()
    }

    /// Exposure the composite pass will apply on the next frame.
    pub fn current_exposure(&self) -> f32 {
        self.post.current_exposure
    }

    /// Selects an opt-in diagnostic view (roughness, emission, cover, pool,
    /// geometric up, street environment). `Off` is the shipped default.
    pub fn set_debug_view(&mut self, view: DebugView) {
        self.debug_view = view;
    }

    /// Enables the district colour grade. Turn it off for non-HK scenes and for a
    /// neutral daylight review; night-ops optics never grade.
    pub fn set_scene_grading(&mut self, enabled: bool) {
        self.scene_grading = enabled;
    }

    /// Overrides the three mist band edges and the maximum mix.
    pub fn set_atmosphere(&mut self, atmosphere: AtmosphereSettings) {
        self.atmosphere = atmosphere.sanitized();
    }

    /// Assigns the baked local street/sky environment for the current region, or
    /// `None` to fall back to the analytic sky reflection. The card is prefiltered
    /// on the CPU; nothing is captured per frame.
    pub fn set_street_env_card(&mut self, card: Option<StreetEnvCard>) {
        match card {
            Some(card) => {
                let clean = card.sanitized();
                self.street_env_sh = clean.bake_sh();
                self.street_env_strength = if clean.intensity > 0.0 { 1.0 } else { 0.0 };
            }
            None => {
                self.street_env_sh = [[0.0; 4]; 4];
                self.street_env_strength = 0.0;
            }
        }
    }

    /// 0.0 when the analytic sky reflection is in use, 1.0 with a card assigned.
    pub fn street_env_strength(&self) -> f32 {
        self.street_env_strength
    }

    pub fn active_cascades(&self) -> usize {
        (self.quality.csm_cascades as usize).clamp(1, CSM_COUNT)
    }

    pub fn add_mesh(&mut self, mesh: GpuMesh) -> usize {
        self.meshes.push(mesh);
        self.meshes.len() - 1
    }

    /// Uploads a CPU mesh with a generated three-tier LOD ladder and registers
    /// the ladder under the returned `lod0` mesh id.
    ///
    /// `lods` supplies the explicit LOD1/LOD2 meshes; any `None` tier is
    /// generated with [`simplify_cpu_mesh`] (grid 24 for LOD1, 10 for LOD2).
    /// `chunk` selects the building ladder (LOD1 at 60 m, combined HLOD at the
    /// 220 m switch) instead of the prop ladder (40 m / 110 m).
    pub fn add_mesh_with_lods(
        &mut self,
        label: &str,
        cpu: &CpuMesh,
        lods: [Option<&CpuMesh>; 3],
        hlod: Option<&CpuMesh>,
        chunk: bool,
    ) -> usize {
        let lod0 = self.add_mesh(GpuMesh::from_cpu(&self.ctx.device, label, cpu));
        let lod1_cpu = lods[1]
            .cloned()
            .unwrap_or_else(|| simplify_cpu_mesh(cpu, LOD1_DIVISIONS));
        let lod1 = self.add_mesh(GpuMesh::from_cpu(
            &self.ctx.device,
            &format!("{label}_lod1"),
            &lod1_cpu,
        ));
        let lod2_cpu = match (lods[2], hlod) {
            (Some(explicit), _) => explicit.clone(),
            (None, Some(hlod)) => hlod.clone(),
            (None, None) => simplify_cpu_mesh(cpu, LOD2_DIVISIONS),
        };
        let lod2 = self.add_mesh(GpuMesh::from_cpu(
            &self.ctx.device,
            &format!("{label}_lod2"),
            &lod2_cpu,
        ));
        let aabb = mesh_aabb(cpu);
        let group = if chunk {
            LodGroup::chunk(lod0, lod1, lod2, aabb)
        } else {
            LodGroup::prop(lod0, lod1, lod2, aabb)
        };
        self.lods.set(lod0, group);
        lod0
    }

    /// Registers an explicit LOD ladder for an existing `lod0` mesh.
    pub fn set_lod_group(&mut self, mesh_id: usize, group: LodGroup) {
        self.lods.set(mesh_id, group);
    }

    /// Makes a registered ladder switch tiers with hysteresis. Only the v0.2.12
    /// leaf tiers opt in; every other ladder keeps the stateless thresholds.
    pub fn set_lod_hysteresis(&mut self, mesh_id: usize, fraction: f32) {
        self.lods.set_hysteresis(mesh_id, fraction);
    }

    pub fn lod_group(&self, mesh_id: usize) -> Option<&LodGroup> {
        self.lods.get(mesh_id)
    }

    /// Adds a proximity-streamable material.
    ///
    /// The material must be built with [`PbrMaterial::from_dir_streaming`] so it
    /// starts on its always-resident 128² mips; the residency system promotes it
    /// to the high-resolution set inside `high_res_tex_radius` and evicts it
    /// beyond 130 m.
    pub fn add_streaming_material(&mut self, mat: PbrMaterial) -> usize {
        let id = self.materials.len();
        self.residency.register(id, &mat);
        self.materials.push(mat);
        id
    }

    /// Materials currently holding streamed high-resolution textures.
    pub fn resident_material_count(&self) -> usize {
        self.residency.resident_count()
    }

    /// Materials currently decoding their high-resolution channel set.
    pub fn loading_material_count(&self) -> usize {
        self.residency.loading_count()
    }

    pub fn replace_mesh(&mut self, id: usize, mesh: GpuMesh) {
        if let Some(slot) = self.meshes.get_mut(id) {
            *slot = mesh;
        }
    }

    pub fn replace_raw_mesh(&mut self, id: usize, label: &str, verts: &[Vertex], indices: &[u32]) {
        let ds = self.meshes.get(id).is_some_and(|m| m.double_sided);
        self.replace_raw_mesh_ds(id, label, verts, indices, ds);
    }

    pub fn replace_raw_mesh_ds(
        &mut self,
        id: usize,
        label: &str,
        verts: &[Vertex],
        indices: &[u32],
        double_sided: bool,
    ) {
        let mut mesh = if verts.is_empty() || indices.is_empty() {
            GpuMesh::empty(&self.ctx.device, label)
        } else {
            GpuMesh::from_raw(&self.ctx.device, label, verts, indices)
        };
        // Callers pass `has_hole` to upgrade a carved thin shell to two-sided;
        // a mesh that was authored double-sided (leaf cards) must never be
        // downgraded by a carve rewrite.
        let previous = self.meshes.get(id).is_some_and(|m| m.double_sided);
        mesh.double_sided = double_sided || previous;
        self.replace_mesh(id, mesh);
    }

    pub fn update_mesh_vertices(&self, id: usize, verts: &[Vertex]) {
        if let Some(mesh) = self.meshes.get(id) {
            self.ctx
                .queue
                .write_buffer(&mesh.vertex_buf, 0, bytemuck::cast_slice(verts));
        }
    }

    pub fn add_material(&mut self, mat: PbrMaterial) -> usize {
        self.materials.push(mat);
        self.materials.len() - 1
    }

    pub fn set_steam_vents(&mut self, vents: &[Vec3]) {
        let count = vents.len().min(16);
        self.steam_vent_count = count as u32;
        if count > 0 {
            let mut data = vec![[0.0f32; 4]; 16];
            for (i, v) in vents.iter().take(count).enumerate() {
                data[i] = [v.x, v.y, v.z, 0.55];
            }
            self.ctx
                .queue
                .write_buffer(&self.steam_buf, 0, bytemuck::cast_slice(&data));
        }
    }

    pub fn render_frame(
        &mut self,
        cam: &CameraParams,
        frame: &FrameParams,
        occluders: &[Aabb],
        lights: &[LocalLightGpu],
        world_draws: &[DrawCmd],
        viewmodel_draws: &[DrawCmd],
    ) {
        self.render_frame_inner(
            cam,
            frame,
            occluders,
            lights,
            world_draws,
            viewmodel_draws,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn capture_frame_png(
        &mut self,
        cam: &CameraParams,
        frame: &FrameParams,
        occluders: &[Aabb],
        lights: &[LocalLightGpu],
        world_draws: &[DrawCmd],
        viewmodel_draws: &[DrawCmd],
        path: &Path,
    ) {
        self.render_frame_inner(
            cam,
            frame,
            occluders,
            lights,
            world_draws,
            viewmodel_draws,
            Some(path),
        );
    }

    /// Draws one frame with the flat editor renderer.
    ///
    /// Only reached when [`Self::flat_editor_active`] is true, so the HDR frame
    /// never runs for an editor frame and the game path keeps its exact draw
    /// count. No shadow, GI, volumetric or post resource is sampled or cleared.
    fn render_flat_frame(
        &mut self,
        cam: &CameraParams,
        _frame: &FrameParams,
        world_draws: &[DrawCmd],
        capture_path: Option<&Path>,
    ) {
        let (sun_dir, sun_color, sun_int, _, _) = self.weather.evaluate_daylight();
        let (w, h) = self.ctx.size;
        let capture_tex = capture_path.map(|_| {
            self.ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("flat_capture_tex"),
                size: wgpu::Extent3d {
                    width: w.max(1),
                    height: h.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.ctx.config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        });

        let surface_output = if capture_tex.is_none() {
            // Headless contexts have no swapchain; only capture runs can draw.
            let Some(surface) = self.ctx.surface.as_ref() else {
                return;
            };
            match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t)
                | wgpu::CurrentSurfaceTexture::Suboptimal(t) => Some(t),
                _ => {
                    self.ctx.resize(self.ctx.size.0, self.ctx.size.1);
                    return;
                }
            }
        } else {
            None
        };
        let color_view = if let Some(ref ctex) = capture_tex {
            ctex.create_view(&wgpu::TextureViewDescriptor::default())
        } else {
            surface_output
                .as_ref()
                .unwrap()
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default())
        };

        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("flat_frame_enc"),
            });
        let mut stats = FlatStats::default();
        if let Some(flat) = self.flat.as_mut() {
            let flat_frame = FlatFrame {
                camera: cam,
                size: (w, h),
                sun_dir,
                sun_color,
                sun_intensity: sun_int,
                ambient: 1.0,
                clear_color: wgpu::Color {
                    r: 0.09,
                    g: 0.10,
                    b: 0.12,
                    a: 1.0,
                },
            };
            let scene = FlatScene::new(world_draws, &self.meshes, &self.flat_overlays);
            stats = flat.draw(
                &self.ctx.device,
                &self.ctx.queue,
                &mut encoder,
                &color_view,
                &flat_frame,
                &scene,
            );
        }
        self.stats = FrameStats {
            world_draws: world_draws.len(),
            visible_draws: stats.world_draws,
            shadow_draws: 0,
            viewmodel_draws: 0,
            frame_tris: stats.tris,
            shadow_tris: 0,
            draw_batches: stats.batches,
            shadow_batches: 0,
            cull_ms: 0.0,
        };
        // Editor HUD (v0.2.4 E): the inspector, snap/save state and command help
        // are ordinary 2D HUD vertices, drawn in their own load pass after the
        // flat content. No HDR/post resource is involved.
        if self.hud.vertex_count() > 0 {
            self.hud.flush_text(&self.ctx.queue);
            let mut hud_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("flat_hud_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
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
            self.hud.render(&self.ctx.queue, &mut hud_pass, (w, h));
        }
        self.ctx.queue.submit(std::iter::once(encoder.finish()));

        if let Some(ctex) = capture_tex {
            if let Some(out_path) = capture_path {
                match crate::flat::save_texture_png(
                    &self.ctx.device,
                    &self.ctx.queue,
                    &ctex,
                    w.max(1),
                    h.max(1),
                    self.ctx.config.format,
                    out_path,
                ) {
                    Ok(()) => println!("Saved flat screenshot to {}", out_path.display()),
                    Err(e) => eprintln!("Failed to save flat screenshot: {e}"),
                }
            }
        } else if let Some(output) = surface_output {
            self.ctx.queue.present(output);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_frame_inner(
        &mut self,
        cam: &CameraParams,
        frame: &FrameParams,
        occluders: &[Aabb],
        lights: &[LocalLightGpu],
        world_draws: &[DrawCmd],
        viewmodel_draws: &[DrawCmd],
        capture_path: Option<&Path>,
    ) {
        // Workstream F: the editor path replaces the whole HDR frame instead of
        // rendering an unused HDR frame first. With the editor off this branch
        // is never taken and the game path below is unchanged.
        if self.flat_editor_active() {
            self.render_flat_frame(cam, frame, world_draws, capture_path);
            return;
        }

        // TAA replaces FXAA; RCAS in the grade pass stays enabled.
        let taa_active = self.quality.taa_enabled;
        self.post.fxaa_enabled = self.quality.fxaa && !taa_active;

        // v0.3.1 P3D/I4: cinematic post per-frame setup. Capture runs pin grain
        // and snap auto-exposure; Standard/Ultra pick the weather LUT band and
        // vignette strength. Only uploads when a value actually changes.
        let deterministic = capture_path.is_some() || self.post.exposure_lock.is_some();
        if deterministic != self.capture_deterministic {
            self.post.set_capture_deterministic(deterministic);
            self.capture_deterministic = deterministic;
        }
        let (lut_strength, vignette) = match self.quality_preset {
            QualityPreset::Performance => (0.0, 0.0),
            QualityPreset::Standard => (0.85, 0.25),
            QualityPreset::Ultra => (1.0, 0.30),
        };
        let rain = self.weather.mode == crate::weather::WeatherMode::Monsoon;
        let desired_lut = if lut_strength > 0.0 {
            crate::lut::lut_params_for_hour(self.weather.time_of_day, rain, lut_strength)
        } else {
            LutParams::default()
        };
        if self.post.lut_params != desired_lut || (self.post.vignette - vignette).abs() > 1e-6 {
            self.post.set_lut_params(desired_lut);
            self.post.set_vignette(vignette);
        }
        // F7: allocate reflection targets / decal atlases only while enabled.
        self.ssr
            .set_enabled(&self.ctx.device, self.quality.ssr_enabled);
        self.planar
            .set_enabled(&self.ctx.device, self.quality.planar_reflections);
        self.sync_planar_depth();
        if self.quality.decal_enabled && !self.decal_atlas_loaded {
            self.ensure_decal_atlas();
        }

        let (sun_dir, sun_color, sun_int, sky_zenith, sky_horizon) =
            self.weather.evaluate_daylight();
        self.post
            .update_exposure(frame.indoor_factor, sun_int, frame.dt);
        // v0.3.1 hotfix: keep night exposure moody. The GPU auto-exposure EV
        // ceiling is shaped per time of day (day 1.19x, dusk 1.0x, night 0.78x)
        // with a small night bias, so a dark 22:00 scene can never be lifted to
        // daylight the way the old +8 EV window did.
        {
            let (day_w, dusk_w, night_w) =
                crate::weather::time_of_day_weights(self.weather.time_of_day);
            self.post.exposure_state.ev_min = -1.25;
            self.post.exposure_state.ev_max = 0.25 * day_w - 0.35 * night_w + 0.0 * dusk_w;
            self.post.exposure_state.bias =
                (self.post.exposure_bias - 0.5 * night_w).clamp(-8.0, 8.0);
        }
        self.gi.update_and_upload(
            &self.ctx.queue,
            sun_dir,
            sun_color,
            sun_int,
            sky_zenith,
            sky_horizon,
            occluders,
            lights,
        );
        self.volumetrics.step_and_upload(&self.ctx.queue, frame.dt);

        let view_proj = cam.proj * cam.view;
        let active_cascades = self.active_cascades();
        let (csm_mats, csm_splits) = ShadowCascadeSystem::compute_cascade_matrices(
            cam.pos,
            sun_dir,
            self.shadows.resolution,
            active_cascades as u32,
        );
        let cam_frustum = Frustum::from_view_proj(view_proj);
        let csm_frustums = csm_mats.map(Frustum::from_view_proj);

        // Distance tiers + frustum + LOD/HLOD resolution. Tier budgets scale with
        // `lod_bias` (0.70/1.00/1.35); buildings keep their hard 1,400 m horizon.
        let lod_bias = self.quality.lod_bias;
        self.visible_draws.clear();
        self.visible_dedup.clear();
        self.shadow_dedup.clear();
        for cvec in &mut self.cascade_draw_indices {
            cvec.clear();
        }
        let cull_start = std::time::Instant::now();
        let mut frame_tris = 0usize;
        let mut shadow_tris = 0usize;

        for (di, cmd) in world_draws.iter().enumerate() {
            let Some(mesh) = self.meshes.get(cmd.mesh_id) else {
                continue;
            };
            if mesh.index_count == 0 || mesh.bound_radius <= 0.0 {
                continue;
            }
            let (wc, wr) = world_sphere(cmd, mesh);
            // Cheap reject before the frustum test: sub-28 cm debris beyond 60 m
            // can never contribute a pixel.
            if wr < 0.28 && wc.distance_squared(cam.pos) > 3600.0 {
                continue;
            }
            let Some(cull) = culling::resolve_world_draw(
                cam.pos,
                &cam_frustum,
                cmd.mesh_id,
                wc,
                wr,
                lod_bias,
                &self.lods,
            ) else {
                continue;
            };
            let Some(resolved) = self.meshes.get(cull.mesh_id) else {
                continue;
            };
            if resolved.index_count == 0 {
                continue;
            }
            if cull.hlod
                && !self
                    .visible_dedup
                    .admit(cull.mesh_id, cmd.material_id, &cmd.model)
            {
                continue;
            }
            self.visible_draws.push(VisibleDraw {
                draw_index: di,
                mesh_id: cull.mesh_id,
                material_id: cmd.material_id,
                double_sided: resolved.double_sided,
                alpha: self.materials[cmd.material_id].alpha_blend,
            });
            frame_tris += resolved.index_count as usize / 3;
            if cmd.cast_shadow && wr >= 0.16 {
                for (ci, cf) in csm_frustums.iter().enumerate().take(active_cascades) {
                    if !culling::casts_shadow_in_cascade(&cull, cf, wc, wr) {
                        continue;
                    }
                    if cull.hlod && !self.shadow_dedup.admit(cull.mesh_id, ci, &cmd.model) {
                        continue;
                    }
                    self.cascade_draw_indices[ci].push((di, cull.mesh_id));
                    shadow_tris += resolved.index_count as usize / 3;
                }
            }
        }

        // Largest `(alpha, double_sided, material, mesh)` runs first so an
        // instanced batch is submitted with a single `draw_indexed` call; the
        // alpha key keeps glass batches after the opaque pass.
        self.visible_draws
            .sort_unstable_by_key(|v| (v.alpha, v.double_sided, v.material_id, v.mesh_id));
        for cvec in &mut self.cascade_draw_indices {
            cvec.sort_unstable_by_key(|&(_, mesh_id)| mesh_id);
        }

        let (ps_a, ps_b, pf_l, pf_r) =
            if let Some((hips, head, fl, fr, ground_y)) = frame.player_shadow {
                (
                    [hips.x, hips.y, hips.z, 1.0],
                    [head.x, head.y, head.z, 0.24],
                    [fl.x, fl.y, fl.z, ground_y],
                    [fr.x, fr.y, fr.z, frame.bullet_time],
                )
            } else {
                (
                    [0.0; 4],
                    [0.0; 4],
                    [0.0; 4],
                    [0.0, 0.0, 0.0, frame.bullet_time],
                )
            };

        let (laser_a, laser_b) = match frame.fx.laser {
            Some(l) => (
                [l.start.x, l.start.y, l.start.z, l.intensity],
                [l.end.x, l.end.y, l.end.z, if l.ir { 1.0 } else { 0.0 }],
            ),
            None => ([0.0; 4], [0.0; 4]),
        };
        let (spot_pos, spot_dir, spot_color) = match frame.fx.spot {
            Some(s) => (
                [s.pos.x, s.pos.y, s.pos.z, s.range],
                [s.dir.x, s.dir.y, s.dir.z, s.outer_cos.clamp(0.0, 1.0)],
                [s.color.x, s.color.y, s.color.z, s.intensity],
            ),
            None => ([0.0; 4], [0.0, 0.0, -1.0, 0.0], [0.0; 4]),
        };
        let weather_params = [
            self.weather.mode.code(),
            self.weather.precipitation(),
            self.weather.wind.x,
            self.weather.wetness(),
        ];
        // Time-of-day look tables. Both are pure functions of the scene hour, so
        // the sunset shafts and the grade preset follow the same clock as the sun
        // instead of a per-map hardcoded colour.
        let (fog_params, fog_color, fog_shadow) = crate::post::fog_uniforms(
            &self.weather.evaluate_fog(),
            // Step spacing stays 7.5 m: a preset buys shaft reach, not fewer steps.
            self.quality.volumetric_steps as f32 * 7.5,
        );
        let grade_look = crate::post::grade_look(self.weather.time_of_day);
        let (grade_params, grade_shadows, grade_highlights) =
            crate::post::grade_uniforms(&grade_look);
        let (sky_cloud_a, sky_cloud_b) = crate::lighting::CloudSettings::default().uniforms();

        let frame_u = FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            view: cam.view.to_cols_array_2d(),
            cam_pos: [cam.pos.x, cam.pos.y, cam.pos.z, frame.time],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, sun_int],
            sun_color: [
                sun_color.x,
                sun_color.y,
                sun_color.z,
                self.weather.time_of_day,
            ],
            sky_zenith: [
                sky_zenith.x,
                sky_zenith.y,
                sky_zenith.z,
                self.weather.precipitation(),
            ],
            sky_horizon: [
                sky_horizon.x,
                sky_horizon.y,
                sky_horizon.z,
                self.post.current_exposure,
            ],
            flash_params: [
                frame.flash_alpha,
                frame.damage_vignette,
                frame.indoor_factor,
                if self.post.fxaa_enabled && !taa_active {
                    1.0
                } else {
                    0.0
                },
            ],
            post_params: [
                self.post.streak_strength,
                self.post.grain_strength,
                if self.post.grade_enabled { 1.0 } else { 0.0 },
                frame.fx.view_mode.code(),
            ],
            cascade_splits: csm_splits,
            cascade_mats: csm_mats.map(|m| m.to_cols_array_2d()),
            probe_grid_min: [
                self.gi.volume.origin.x,
                self.gi.volume.origin.y,
                self.gi.volume.origin.z,
                self.gi.volume.cell_size,
            ],
            probe_grid_dims: [
                PROBE_DIMS[0],
                PROBE_DIMS[1],
                PROBE_DIMS[2],
                lights.len().min(64) as u32,
            ],
            smoke_bounds_min: [
                self.volumetrics.bounds_min.x,
                self.volumetrics.bounds_min.y,
                self.volumetrics.bounds_min.z,
                if self.volumetrics.active_center.is_some() {
                    1.0
                } else {
                    0.0
                },
            ],
            smoke_bounds_size: [
                SMOKE_WORLD_SIZE.x,
                SMOKE_WORLD_SIZE.y,
                SMOKE_WORLD_SIZE.z,
                1.4,
            ],
            player_shadow_a: ps_a,
            player_shadow_b: ps_b,
            player_foot_l: pf_l,
            player_foot_r: pf_r,
            laser_a,
            laser_b,
            spot_pos,
            spot_dir,
            spot_color,
            weather: weather_params,
            quality0: [
                self.quality.gtao_directions as f32,
                self.quality.gtao_steps as f32,
                self.quality.contact_shadow_steps as f32,
                if self.quality.gtao_bilateral {
                    1.0
                } else {
                    0.0
                },
            ],
            quality1: [
                self.quality.bloom_scatter,
                self.quality.volumetric_steps as f32,
                self.quality.volumetric_local_lights as f32,
                if self.quality.rcas { 1.0 } else { 0.0 },
            ],
            csm_params: [
                active_cascades as f32,
                self.quality.csm_pcf_taps as f32,
                if self.quality.csm_soft_pcf { 1.0 } else { 0.0 },
                // Spare slot, reused by the sun-shaft pass as its tap count.
                self.quality.shaft_steps as f32,
            ],
            atmosphere: [
                self.atmosphere.band_edges_m[0],
                self.atmosphere.band_edges_m[1],
                self.atmosphere.band_edges_m[2],
                self.atmosphere.max_mix,
            ],
            debug_params: [
                self.debug_view.code(),
                0.0,
                self.street_env_strength,
                if self.scene_grading { 1.0 } else { 0.0 },
            ],
            street_env_sh: self.street_env_sh,
            fog_params,
            fog_color,
            fog_shadow,
            grade_params,
            grade_shadows,
            grade_highlights,
            sky_cloud_a,
            sky_cloud_b,
        };
        self.ctx
            .queue
            .write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame_u));

        // Build the instance storage buffer in batch order: every visible world
        // draw first, then the viewmodel. `visible_draws` keeps counting draw
        // commands (not batches) so `--stats` stays comparable across versions.
        let visible_world_count = self.visible_draws.len();
        self.instance_scratch.clear();
        self.draw_batches.clear();
        for v in &self.visible_draws {
            let cmd = &world_draws[v.draw_index];
            let first_instance = self.instance_scratch.len() as u32;
            self.instance_scratch.push(GpuInstanceData {
                model: cmd.model.to_cols_array_2d(),
                tint_snow: [cmd.tint.x, cmd.tint.y, cmd.tint.z, cmd.snow_weight],
            });
            match self.draw_batches.last_mut() {
                Some(batch)
                    if batch.mesh_id == v.mesh_id
                        && batch.material_id == v.material_id
                        && batch.double_sided == v.double_sided
                        && batch.alpha == v.alpha =>
                {
                    batch.instance_count += 1;
                }
                _ => self.draw_batches.push(DrawBatch {
                    mesh_id: v.mesh_id,
                    material_id: v.material_id,
                    double_sided: v.double_sided,
                    alpha: v.alpha,
                    first_instance,
                    instance_count: 1,
                }),
            }
        }
        let viewmodel_first = self.instance_scratch.len() as u32;
        for cmd in viewmodel_draws {
            self.instance_scratch.push(GpuInstanceData {
                model: cmd.model.to_cols_array_2d(),
                tint_snow: [cmd.tint.x, cmd.tint.y, cmd.tint.z, cmd.snow_weight],
            });
        }
        if self
            .instances
            .write(&self.ctx.device, &self.ctx.queue, &self.instance_scratch)
        {
            self.instance_bg = instance_bind_group(
                &self.ctx.device,
                &self.instance_layout,
                &self.instances.buffer,
            );
        }

        // Shadow instances: one contiguous run per cascade, grouped by resolved mesh.
        self.shadow_instances.clear();
        self.shadow_batches.clear();
        let mut total_shadow_draws = 0usize;
        for ci in 0..active_cascades {
            let start = self.shadow_batches.len() as u32;
            for &(di, mesh_id) in &self.cascade_draw_indices[ci] {
                let cmd = &world_draws[di];
                let masked = self.materials[cmd.material_id].alpha_test;
                let first_instance = self.shadow_instances.len() as u32;
                self.shadow_instances.push(GpuInstanceData {
                    model: cmd.model.to_cols_array_2d(),
                    tint_snow: [0.0; 4],
                });
                total_shadow_draws += 1;
                match self.shadow_batches.last_mut() {
                    Some(batch)
                        if batch.mesh_id == mesh_id
                            && batch.material_id == cmd.material_id
                            && batch.masked == masked =>
                    {
                        batch.instance_count += 1
                    }
                    _ => self.shadow_batches.push(ShadowBatch {
                        mesh_id,
                        material_id: cmd.material_id,
                        masked,
                        first_instance,
                        instance_count: 1,
                    }),
                }
            }
            self.shadow_batch_range[ci] = (start, self.shadow_batches.len() as u32);
        }
        for (ci, slot) in self.shadow_batch_range.iter_mut().enumerate() {
            if ci >= active_cascades {
                *slot = (0, 0);
            }
        }
        let shadow_align = self.shadows.align;
        let mut shadow_uniforms = [ShadowCascadeUniform {
            light_view_proj: [[0.0; 4]; 4],
        }; CSM_COUNT];
        for (ci, cmat) in csm_mats.iter().enumerate() {
            shadow_uniforms[ci] = ShadowCascadeUniform {
                light_view_proj: cmat.to_cols_array_2d(),
            };
        }
        for (ci, su) in shadow_uniforms.iter().enumerate() {
            self.ctx.queue.write_buffer(
                &self.shadows.uniform_buf,
                (ci * shadow_align) as u64,
                bytemuck::bytes_of(su),
            );
        }
        self.shadows
            .write_instances(&self.ctx.device, &self.ctx.queue, &self.shadow_instances);

        // Proximity texture residency: distances are derived from this frame's
        // draws, one decode worker feeds the queue, at most two uploads per frame.
        self.residency
            .observe_draws(cam.pos, world_draws, &self.meshes);
        // Timed after residency observation so `cull_ms` covers only the draw-list
        // build (visibility, LOD resolve, sort, instances, batch grouping).
        let cull_ms = cull_start.elapsed().as_secs_f32() * 1000.0;
        self.residency.update(
            &self.ctx.device,
            &self.ctx.queue,
            &self.mat_layout,
            &mut self.materials,
        );

        self.stats = FrameStats {
            world_draws: world_draws.len(),
            visible_draws: visible_world_count + viewmodel_draws.len(),
            shadow_draws: total_shadow_draws,
            viewmodel_draws: viewmodel_draws.len(),
            frame_tris,
            shadow_tris,
            draw_batches: self.draw_batches.len(),
            shadow_batches: self.shadow_batches.len(),
            cull_ms,
        };

        let (w, h) = self.ctx.size;
        let capture_tex = capture_path.map(|_| {
            self.ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("capture_tex"),
                size: wgpu::Extent3d {
                    width: w.max(1),
                    height: h.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.ctx.config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        });

        let surface_output = if capture_tex.is_none() {
            // Headless contexts have no swapchain; only capture runs can draw.
            let Some(surface) = self.ctx.surface.as_ref() else {
                return;
            };
            match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t)
                | wgpu::CurrentSurfaceTexture::Suboptimal(t) => Some(t),
                _ => {
                    self.ctx.resize(self.ctx.size.0, self.ctx.size.1);
                    return;
                }
            }
        } else {
            None
        };
        let swap_view = if let Some(ref ctex) = capture_tex {
            ctex.create_view(&wgpu::TextureViewDescriptor::default())
        } else {
            surface_output
                .as_ref()
                .unwrap()
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let mut encoder = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame_enc"),
            });

        // 1. Snow compute update (skip when snow is disabled on dry maps)
        if self.weather.precipitation() > 0.001 {
            let particle_count = self.weather.active_particles();
            if particle_count > 0 {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("snow_compute"),
                    timestamp_writes: None,
                });
                cpass.set_pipeline(&self.weather.compute_pipeline);
                cpass.set_bind_group(0, &self.weather.compute_bg, &[]);
                cpass.dispatch_workgroups((particle_count as u32 + 63) / 64, 1, 1);
            }
        }

        // 2. CSM cascades (distance-tier + frustum culled per active cascade)
        self.pass_timers.mark(&mut encoder, 0);
        for (ci, cview) in self
            .shadows
            .cascade_views
            .iter()
            .take(self.active_cascades())
            .enumerate()
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("csm_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: cview,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&self.shadows.pipeline);
            let uniform_off = (ci * shadow_align) as u32;
            rpass.set_bind_group(0, &self.shadows.bind_group, &[uniform_off]);
            let (first_batch, last_batch) = self.shadow_batch_range[ci];
            let mut last_mesh = usize::MAX;
            let mut last_masked = false;
            let mut last_shadow_mat = usize::MAX;
            for batch in &self.shadow_batches[first_batch as usize..last_batch as usize] {
                // Masked casters (leaf cards) run the albedo-cut depth pipeline;
                // everything else keeps the cheaper vertex-only one.
                if batch.masked != last_masked {
                    rpass.set_pipeline(if batch.masked {
                        &self.shadows.masked_pipeline
                    } else {
                        &self.shadows.pipeline
                    });
                    last_masked = batch.masked;
                    last_shadow_mat = usize::MAX;
                }
                if batch.masked && batch.material_id != last_shadow_mat {
                    rpass.set_bind_group(1, &self.materials[batch.material_id].bind_group, &[]);
                    last_shadow_mat = batch.material_id;
                }
                let mesh = &self.meshes[batch.mesh_id];
                if batch.mesh_id != last_mesh {
                    rpass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                    rpass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    last_mesh = batch.mesh_id;
                }
                rpass.draw_indexed(
                    0..mesh.index_count,
                    0,
                    batch.first_instance..batch.first_instance + batch.instance_count,
                );
            }
        }

        // 3. Main HDR World + Sky + Snow Pass
        self.pass_timers.mark(&mut encoder, 1);
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hdr_world"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.post.hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.post.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            rpass.set_pipeline(&self.pbr_pipeline);
            rpass.set_bind_group(0, &self.global_bg, &[]);
            rpass.set_bind_group(2, &self.instance_bg, &[]);
            let mut last_ds = false;
            let mut last_alpha = false;
            let mut last_mat = usize::MAX;
            let mut last_mesh = usize::MAX;
            for batch in &self.draw_batches {
                let mesh = &self.meshes[batch.mesh_id];
                if batch.alpha != last_alpha || batch.double_sided != last_ds {
                    rpass.set_pipeline(if batch.alpha {
                        &self.pbr_pipeline_alpha
                    } else if batch.double_sided {
                        &self.pbr_pipeline_double_sided
                    } else {
                        &self.pbr_pipeline
                    });
                    last_alpha = batch.alpha;
                    last_ds = batch.double_sided;
                }
                if batch.material_id != last_mat {
                    rpass.set_bind_group(1, &self.materials[batch.material_id].bind_group, &[]);
                    last_mat = batch.material_id;
                }
                if batch.mesh_id != last_mesh {
                    rpass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                    rpass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    last_mesh = batch.mesh_id;
                }
                rpass.draw_indexed(
                    0..mesh.index_count,
                    0,
                    batch.first_instance..batch.first_instance + batch.instance_count,
                );
            }

            // Sky behind geometry
            rpass.set_pipeline(&self.sky_pipeline);
            rpass.set_bind_group(0, &self.sky_bg, &[]);
            rpass.draw(0..3, 0..1);

            // Outdoor Snow Particles (skip on dry maps)
            if self.weather.precipitation() > 0.001 {
                let particle_count = self.weather.active_particles();
                if particle_count > 0 {
                    rpass.set_pipeline(&self.weather.render_pipeline);
                    rpass.set_bind_group(0, &self.weather.render_bg, &[]);
                    rpass.draw(0..6, 0..particle_count as u32);
                }
            }

            // Translucent steaming manhole plumes
            if self.steam_vent_count > 0 {
                rpass.set_pipeline(&self.steam_pipeline);
                rpass.set_bind_group(0, &self.steam_bg, &[]);
                rpass.draw(0..6, 0..self.steam_vent_count * 12);
            }

            // Tactical laser sight: additive beam + impact dot, depth-tested so it
            // terminates on the first opaque surface.
            if let Some(laser) = &frame.fx.laser {
                if laser.intensity > 0.001 && laser.start.distance_squared(laser.end) > 0.0025 {
                    rpass.set_bind_group(0, &self.fx_bg, &[]);
                    rpass.set_pipeline(&self.laser_beam_pipeline);
                    rpass.draw(0..6, 0..1);
                    rpass.set_pipeline(&self.laser_impact_pipeline);
                    rpass.draw(0..6, 0..1);
                }
            }
        }

        // 3.5 v0.3.1 P1: SSR + planar reflections + decals + TAA. All of these
        // read the opaque scene colour/depth before the viewmodel pass clears
        // depth, and composite into `post.hdr_view` before bloom/tonemap.
        let wetness = self.weather.wetness();
        let ssr_intensity = crate::ssr::ssr_wetness_intensity(wetness);
        let planar_intensity = crate::planar::planar_wetness_intensity(wetness);
        let mut planar_cfg = self.planar.config();
        planar_cfg.intensity = planar_intensity;
        self.planar.set_config(planar_cfg);

        let ssr_cam = SsrCamera::from_params(cam, CAMERA_NEAR, CAMERA_FAR);
        let ssr_params = SsrParams {
            enabled: self.quality.ssr_enabled,
            half_res: self.quality.ssr_half_res,
            steps: self.quality.ssr_steps,
            max_dist: self.quality.ssr_max_dist,
            intensity: ssr_intensity,
        };
        let planar_params = PlanarParams {
            enabled: self.quality.planar_reflections && planar_intensity > 0.0,
            res_scale: self.quality.planar_res_scale,
            plane_y: self.planar_plane_y,
            // 0 -> shader default 0.35 m band above the mirror plane.
            height: 0.0,
        };

        // 3.5a Half-res SSR ray march.
        self.pass_timers.mark(&mut encoder, 2);
        let ssr_view = self.ssr.encode(
            &mut encoder,
            &self.ctx.queue,
            &self.post.hdr_view,
            &self.post.depth_view,
            &ssr_cam,
            &ssr_params,
        );

        // 3.5b Planar fallback: render the mirrored scene into the planar
        // target with the mirrored camera, then project it onto the ground plane.
        self.pass_timers.mark(&mut encoder, 3);
        let planar_view = if planar_params.enabled {
            let plane_y = self.planar_plane_y;
            let (mirror_view, mirror_proj) = mirror_camera(cam.view, cam.proj, plane_y);
            let mirror_vp = mirror_proj * mirror_view;
            let mirror_pos = mirror_matrix(plane_y).transform_point3(cam.pos);
            let mut mirror_frame = frame_u;
            mirror_frame.view_proj = mirror_vp.to_cols_array_2d();
            mirror_frame.inv_view_proj = mirror_vp.inverse().to_cols_array_2d();
            mirror_frame.view = mirror_view.to_cols_array_2d();
            mirror_frame.cam_pos = [mirror_pos.x, mirror_pos.y, mirror_pos.z, frame.time];
            self.ctx.queue.write_buffer(
                &self.planar_frame_buf,
                0,
                bytemuck::bytes_of(&mirror_frame),
            );
            {
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("planar_mirror_scene"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: self.planar.planar_view(),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.planar_depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                rpass.set_bind_group(0, &self.planar_global_bg, &[]);
                rpass.set_bind_group(2, &self.instance_bg, &[]);
                let mut last_pipe_ds = None;
                let mut last_mat = usize::MAX;
                let mut last_mesh = usize::MAX;
                for batch in &self.draw_batches {
                    // Opaque world geometry only; translucent glass skips.
                    if batch.alpha {
                        continue;
                    }
                    // Skip batches whose bounds lie entirely below the mirror plane.
                    let any_above = (batch.first_instance
                        ..batch.first_instance + batch.instance_count)
                        .any(|i| {
                            let Some(v) = self.visible_draws.get(i as usize) else {
                                return false;
                            };
                            let cmd = &world_draws[v.draw_index];
                            let mesh = &self.meshes[batch.mesh_id];
                            let (c, r) = world_sphere(cmd, mesh);
                            c.y + r >= plane_y - 0.02
                        });
                    if !any_above {
                        continue;
                    }
                    let ds = batch.double_sided;
                    if last_pipe_ds != Some(ds) {
                        // Mirroring flips winding: cull front faces, or no cull
                        // for double-sided geometry.
                        rpass.set_pipeline(if ds {
                            &self.pbr_pipeline_double_sided
                        } else {
                            &self.pbr_pipeline_mirrored
                        });
                        last_pipe_ds = Some(ds);
                    }
                    if batch.material_id != last_mat {
                        rpass.set_bind_group(1, &self.materials[batch.material_id].bind_group, &[]);
                        last_mat = batch.material_id;
                    }
                    let mesh = &self.meshes[batch.mesh_id];
                    if batch.mesh_id != last_mesh {
                        rpass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                        rpass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        last_mesh = batch.mesh_id;
                    }
                    rpass.draw_indexed(
                        0..mesh.index_count,
                        0,
                        batch.first_instance..batch.first_instance + batch.instance_count,
                    );
                }
                // Sky fills the reflection where no geometry was mirrored.
                rpass.set_pipeline(&self.sky_pipeline);
                rpass.set_bind_group(0, &self.planar_sky_bg, &[]);
                rpass.draw(0..3, 0..1);
            }
            self.planar.encode(
                &mut encoder,
                &self.ctx.queue,
                &self.post.hdr_view,
                &self.post.depth_view,
                self.planar.planar_view(),
                &ssr_cam,
                &planar_params,
            )
        } else {
            None
        };

        // 3.5c Composite: `hdr.rgb += ssr.rgb + planar.rgb * (1 - ssr.a)`.
        if ssr_view.is_some() || planar_view.is_some() {
            self.post.render_reflection_composite(
                &mut encoder,
                &self.post.hdr_view,
                ssr_view,
                planar_view,
            );
        }

        // 3.5d Projected decals (premultiplied alpha blend into the HDR scene).
        self.pass_timers.mark(&mut encoder, 4);
        self.decal.encode(
            &mut encoder,
            &self.ctx.queue,
            &self.post.hdr_view,
            &self.post.depth_view,
            &ssr_cam,
            self.quality.decal_enabled,
        );

        // 3.5e TAA resolve (disabled by default; gated on the perf probe). The
        // resolved history is blitted back into `post.hdr_view` so bloom, GTAO,
        // composite and grade all consume the anti-aliased image.
        // Capture the previous view-projection before TAA updates it so camera
        // motion blur reprojects against last frame. First frame / camera cuts
        // fall back to the current view-projection (no smear).
        let prev_vp_for_mb = if self.quality.motion_blur_enabled
            && self.prev_view_proj != Mat4::IDENTITY
            && self.prev_view_proj.is_finite()
            && self
                .prev_view_proj
                .inverse()
                .transform_point3(Vec3::ZERO)
                .distance(cam.pos)
                <= 25.0
        {
            self.prev_view_proj
        } else {
            view_proj
        };
        self.pass_timers.mark(&mut encoder, 5);
        if taa_active {
            let prev_cam_pos = self.prev_view_proj.inverse().transform_point3(Vec3::ZERO);
            let cam_cut = !self.prev_view_proj.is_finite()
                || !view_proj.is_finite()
                || prev_cam_pos.distance(cam.pos) > 25.0;
            if cam_cut {
                self.taa.reset_history();
                self.taa_frame_index = 0;
            }
            let taa_params = TaaParams {
                enabled: true,
                blend: self.quality.taa_blend,
                sharpen: 0.0,
            };
            let taa_cam = TaaCamera::new(view_proj, self.prev_view_proj, CAMERA_NEAR, CAMERA_FAR);
            let resolved = self.taa.resolve(
                &self.ctx.device,
                &self.ctx.queue,
                &mut encoder,
                &self.post.hdr_view,
                &self.post.depth_view,
                &taa_cam,
                &taa_params,
            );
            self.post
                .render_taa_blit(&mut encoder, resolved, &self.post.hdr_view);
            self.prev_view_proj = view_proj;
            self.taa_frame_index = self.taa_frame_index.wrapping_add(1);
        } else {
            self.prev_view_proj = view_proj;
            self.taa_frame_index = 0;
        }

        // 3.5f Cinematic post: camera motion blur then DOF, in place on
        // `hdr_view`. Both read the scene depth before the viewmodel pass
        // clears it, and both no-op when their preset flag is off.
        self.pass_timers.mark(&mut encoder, 6);
        let mb_cam = MotionBlurCamera::from_ssr(&ssr_cam, prev_vp_for_mb);
        self.post.render_motion_blur(
            &mut encoder,
            mb_cam,
            &MotionBlurParams {
                enabled: self.quality.motion_blur_enabled,
                shutter: self.quality.motion_blur_shutter,
                max_velocity: 32.0,
            },
        );
        self.pass_timers.mark(&mut encoder, 7);
        let dof_cam = DofCamera::from_ssr(&ssr_cam, 0.0);
        // v0.3.1 hotfix: gameplay DOF focuses on the player body with a wide
        // in-focus band and a tiny max CoC, so only the far skyline softens.
        // The old fixed 20 m focus / 10 m range / 4 px CoC blurred the whole
        // third-person frame (foreground character AND background) at once.
        let dof_focus = frame
            .player_shadow
            .map(|(hips, _, _, _, _)| (hips - cam.pos).length())
            .filter(|d| d.is_finite() && *d > 0.2)
            .unwrap_or(12.0)
            .clamp(2.0, 24.0);
        let dof_params = DofParams {
            enabled: self.quality.dof_enabled,
            focus_dist: dof_focus,
            focus_range: (dof_focus * 0.9).max(6.0),
            aperture: 1.4,
            max_coc: 1.5,
        };
        self.post.render_dof(&mut encoder, dof_cam, &dof_params);

        // 4. Froxel Volumetric Lighting + 3D Smoke Pass
        self.pass_timers.mark(&mut encoder, 8);
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vol_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.volumetrics.target_view,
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
            rpass.set_pipeline(&self.volumetrics.pipeline);
            rpass.set_bind_group(0, self.volumetrics.bind_group.as_ref().unwrap(), &[]);
            rpass.draw(0..3, 0..1);
        }

        // 4b. Quarter-res screen-space sun shafts, while scene depth is intact.
        // The performance preset sets zero taps, so it records no pass at all.
        self.pass_timers.mark(&mut encoder, 9);
        if self.quality.shaft_steps >= 2 {
            self.post.render_sun_shafts(&mut encoder);
        }

        // 5. Viewmodel Pass (depth cleared so gun never clips walls, rendered before tonemap)
        self.pass_timers.mark(&mut encoder, 10);
        if !viewmodel_draws.is_empty() {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewmodel_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.post.hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.post.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&self.pbr_pipeline);
            rpass.set_bind_group(0, &self.global_bg, &[]);
            rpass.set_bind_group(2, &self.instance_bg, &[]);
            for (vi, cmd) in viewmodel_draws.iter().enumerate() {
                let idx = viewmodel_first + vi as u32;
                let mesh = &self.meshes[cmd.mesh_id];
                let mat = &self.materials[cmd.material_id];
                rpass.set_bind_group(1, &mat.bind_group, &[]);
                rpass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                rpass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..mesh.index_count, 0, idx..idx + 1);
            }
        }

        // 5.5. Half-Res GTAO + Contact Shadows + 5-Mip Dual-Kawase HDR Bloom
        self.pass_timers.mark(&mut encoder, 11);
        self.post.render_pre_passes(&mut encoder);

        // 6. Post-Process (GTAO + Bloom + Volumetrics + ACES + FXAA + RCAS) + 2D HUD
        // 6a. HDR scene -> tonemapped display-referred LDR buffer
        self.pass_timers.mark(&mut encoder, 12);
        self.post.render_composite(&mut encoder);

        // 6b. LDR grade (FXAA + RCAS + colour grade + grain) -> swapchain, HUD on top.
        // While RETRO is on the grade chain is replaced by the 480x270 point-sampled
        // 256-colour pass and its nearest upscale; the HUD still draws at full
        // resolution over the result.
        {
            // Glyphs rasterised while the HUD was built go to the atlas before
            // the pass samples it.
            self.hud.flush_text(&self.ctx.queue);
            self.pass_timers.mark(&mut encoder, 13);
            if self.post.retro_enabled() {
                self.post.render_retro(&mut encoder, &swap_view);
                let mut rpass = self.post.begin_overlay_pass(&mut encoder, &swap_view);
                self.hud.render(&self.ctx.queue, &mut rpass, self.ctx.size);
            } else {
                let mut rpass = self.post.begin_grade_pass(&mut encoder, &swap_view);
                self.hud.render(&self.ctx.queue, &mut rpass, self.ctx.size);
            }
        }
        self.pass_timers.mark(&mut encoder, 14);

        if let (Some(ctex), Some(out_path)) = (capture_tex, capture_path) {
            let cw = w.max(1);
            let ch = h.max(1);
            let unpadded_bpr = cw * 4;
            let padded_bpr = unpadded_bpr.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let staging = self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("capture_staging"),
                size: (padded_bpr * ch) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &ctex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_bpr),
                        rows_per_image: Some(ch),
                    },
                },
                wgpu::Extent3d {
                    width: cw,
                    height: ch,
                    depth_or_array_layers: 1,
                },
            );
            self.pass_timers.resolve(&mut encoder);
            self.ctx.queue.submit(std::iter::once(encoder.finish()));
            let slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            let _ = self.ctx.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            if let Ok(Ok(())) = rx.recv() {
                if let Ok(mapped) = slice.get_mapped_range() {
                    let is_bgra = matches!(
                        self.ctx.config.format,
                        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
                    );
                    let mut rgba = vec![0u8; (cw * ch * 4) as usize];
                    for row in 0..ch as usize {
                        let src = &mapped[row * padded_bpr as usize
                            ..row * padded_bpr as usize + unpadded_bpr as usize];
                        let dst = &mut rgba
                            [row * unpadded_bpr as usize..(row + 1) * unpadded_bpr as usize];
                        dst.copy_from_slice(src);
                        if is_bgra {
                            for px in dst.chunks_exact_mut(4) {
                                px.swap(0, 2);
                            }
                        }
                    }
                    drop(mapped);
                    if let Err(e) =
                        image::save_buffer(out_path, &rgba, cw, ch, image::ColorType::Rgba8)
                    {
                        eprintln!("Failed to save screenshot {}: {e}", out_path.display());
                    } else {
                        println!("Saved screenshot to {}", out_path.display());
                    }
                }
                staging.unmap();
            }
            // Pass costs are read once the capture frame has fully completed, so
            // the numbers cover real GPU time instead of encode time.
            if self.pass_timers.enabled()
                && self
                    .pass_timers
                    .read(&self.ctx.device, &self.ctx.queue)
                    .is_some()
            {
                let summary = self.pass_timers.summary();
                println!("[pass-costs] {summary}");
            }
        } else {
            self.ctx.queue.submit(std::iter::once(encoder.finish()));
            if let Some(output) = surface_output {
                self.ctx.queue.present(output);
            }
        }
    }
}

/// Builds the PBR global bind group for an arbitrary frame-uniform buffer. Used
/// for the main view and for the mirrored planar-reflection camera.
fn make_global_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    frame_buf: &wgpu::Buffer,
    gi: &DynamicGiSystem,
    shadows: &ShadowCascadeSystem,
    weather: &WeatherSystem,
    linear_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pbr_global_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: gi.lights_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: gi.probe_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&shadows.array_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&shadows.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&weather.roof_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(linear_sampler),
            },
        ],
    })
}

/// Depth target for the mirrored planar-scene render at `size`.
fn create_planar_depth(
    device: &wgpu::Device,
    size: (u32, u32),
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("planar_depth"),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

/// 1x1 solid placeholder texture used for the decal atlas before the decal
/// layer is first enabled (`srgb`: opaque white albedo; else flat +Y normal).
fn create_solid_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &'static str,
    srgb: bool,
) -> (wgpu::Texture, wgpu::TextureView) {
    let format = if srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let pixel: [u8; 4] = if srgb {
        [255, 255, 255, 255]
    } else {
        [128, 128, 255, 255]
    };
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
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &pixel,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

/// Loads one decal atlas PNG (`srgb` selects `Rgba8UnormSrgb`). Missing files
/// fall back to a 1x1 neutral texel so the decal pass stays valid (albedo:
/// opaque white, normal: flat +Y) and simply renders nothing visible.
fn load_decal_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    file: &str,
    srgb: bool,
) -> (wgpu::Texture, wgpu::TextureView) {
    let format = if srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let candidates = [
        Path::new("assets/textures/decals").join(file),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/textures/decals")
            .join(file),
    ];
    let loaded = candidates
        .iter()
        .find_map(|path| image::open(path).ok())
        .map(|img| img.to_rgba8());
    let (width, height, data) = match loaded {
        Some(img) => {
            let (w, h) = img.dimensions();
            (w.max(1), h.max(1), img.into_raw())
        }
        None => {
            eprintln!(
                "[decals] atlas {file} not found; using neutral 1x1 fallback (decals disabled visually)"
            );
            if srgb {
                (1, 1, vec![255u8, 255, 255, 255])
            } else {
                (1, 1, vec![128u8, 128, 255, 255])
            }
        }
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("decal_atlas"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * width),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn bgl_uniform(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bgl_ssbo(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bgl_depth_array(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    }
}

fn instance_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("instance_bg"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

/// Streamed high-resolution edge length for a preset.
fn high_res_size_for(preset: QualityPreset) -> u32 {
    match preset {
        QualityPreset::Performance => HIGH_RES_SIZE_PERFORMANCE,
        QualityPreset::Standard | QualityPreset::Ultra => HIGH_RES_SIZE,
    }
}

/// Local-space AABB of a CPU mesh, stored in LOD metadata.
fn mesh_aabb(cpu: &CpuMesh) -> Aabb {
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for v in &cpu.verts {
        let p = Vec3::from(v.pos);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    if cpu.verts.is_empty() {
        Aabb::from_center_half(Vec3::ZERO, Vec3::ZERO)
    } else {
        Aabb { min: lo, max: hi }
    }
}

/// Untouched low-mip edge length used by streaming materials.
#[inline]
pub(crate) fn world_sphere(cmd: &DrawCmd, mesh: &GpuMesh) -> (Vec3, f32) {
    let center = cmd.model.transform_point3(mesh.bound_center);
    let sx = cmd.model.x_axis.truncate().length_squared();
    let sy = cmd.model.y_axis.truncate().length_squared();
    let sz = cmd.model.z_axis.truncate().length_squared();
    let max_s = sx.max(sy).max(sz).sqrt();
    (center, mesh.bound_radius * max_s)
}

#[cfg(test)]
mod tests;
