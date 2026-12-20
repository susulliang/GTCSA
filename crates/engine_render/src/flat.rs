//! Flat-lit editor renderer (v0.2.4 workstream F).
//!
//! A deliberately separate forward path from the HDR/PBR game renderer: one
//! triangle pipeline, one line pipeline for editor overlays and a single
//! `Depth32Float` attachment. It binds a frame uniform, a flat material uniform
//! and the shared instance storage buffer and nothing else — no shadow maps, GI
//! probes, volumetrics, bloom/tonemap/SSAO inputs or temporal resources.
//!
//! The pipeline targets the format configured on the surface, including BGRA.
//! For `*Srgb` targets the shader writes linear colour and lets the GPU encode;
//! for UNORM targets (what `RenderContext` currently configures) it applies the
//! sRGB transfer function itself.
//!
//! Content is shared with the game path: [`DrawCmd`], [`GpuMesh`] and
//! [`GpuInstanceData`] are reused unchanged. Per-draw colour is `DrawCmd::tint`;
//! [`FlatMaterial`] only supplies the material's linear albedo.

use std::path::Path;

use bytemuck::{Pod, Zeroable};
use engine_core::Aabb;
use glam::Vec3;
use wgpu::util::DeviceExt;

use crate::mesh::{GpuMesh, Vertex};
use crate::renderer::{CameraParams, DrawCmd, GpuInstanceData, InstanceBuffer};

/// Depth format of the flat path. Matches the HDR scene depth so the editor can
/// reuse conventions without importing any HDR resource.
pub const FLAT_DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Editor grid spacing, in metres.
pub const FLAT_GRID_SPACING_M: f32 = 1.0;

/// The standalone flat shader. Parsed and validated by the `engine_render`
/// shader test, and asserted to declare no texture/sampler bindings.
pub const FLAT_SHADER_SRC: &str = include_str!("../../../assets/shaders/flat.wgsl");

/// True for the eight-bit surface formats the flat path can target. Both BGRA
/// and RGBA variants are accepted because the adapter chooses the surface
/// format, and BGRA is the common Windows/Vulkan/Metal configuration.
pub fn supports_target_format(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm
            | wgpu::TextureFormat::Bgra8UnormSrgb
            | wgpu::TextureFormat::Rgba8Unorm
            | wgpu::TextureFormat::Rgba8UnormSrgb
    )
}

/// Whether the target stores sRGB-encoded values. When true the shader emits
/// linear colour and the hardware performs the transfer function.
pub fn target_is_srgb(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
    )
}

/// One buffer binding of the flat path. Kept as data (and used to build the real
/// layouts) so `flat_path_has_no_shadow_or_gi_bindings` can assert the structure
/// without poking at opaque wgpu objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlatBindingKind {
    Uniform,
    Storage,
}

/// A single declared binding of the flat path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlatBindingDesc {
    pub group: u32,
    pub binding: u32,
    pub kind: FlatBindingKind,
    pub visibility: wgpu::ShaderStages,
}

impl FlatBindingDesc {
    /// Every flat binding is a buffer binding; the flat path has no textures or
    /// samplers at all.
    pub fn is_buffer(self) -> bool {
        matches!(
            self.kind,
            FlatBindingKind::Uniform | FlatBindingKind::Storage
        )
    }
}

/// The complete bind-group plan of the flat path: frame uniform, material
/// uniform and instance storage. Exactly three groups, one buffer each.
pub const FLAT_BINDING_PLAN: [FlatBindingDesc; 3] = [
    FlatBindingDesc {
        group: 0,
        binding: 0,
        kind: FlatBindingKind::Uniform,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
    },
    FlatBindingDesc {
        group: 1,
        binding: 0,
        kind: FlatBindingKind::Uniform,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
    },
    FlatBindingDesc {
        group: 2,
        binding: 0,
        kind: FlatBindingKind::Storage,
        visibility: wgpu::ShaderStages::VERTEX,
    },
];

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FlatFrameUniform {
    view_proj: [[f32; 4]; 4],
    cam_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FlatMaterialUniform {
    base_color: [f32; 4],
}

/// Per-frame constants for the flat pass.
pub struct FlatFrame<'a> {
    pub camera: &'a CameraParams,
    /// Colour/depth target size in physical pixels.
    pub size: (u32, u32),
    pub sun_dir: Vec3,
    pub sun_color: Vec3,
    pub sun_intensity: f32,
    /// Constant ambient strength applied with the fixed ambient tint.
    pub ambient: f32,
    pub clear_color: wgpu::Color,
}

impl<'a> FlatFrame<'a> {
    /// Editor defaults: neutral grey background and a single key light.
    pub fn new(camera: &'a CameraParams, size: (u32, u32)) -> Self {
        Self {
            camera,
            size,
            sun_dir: Vec3::new(-0.45, 0.82, 0.35).normalize(),
            sun_color: Vec3::new(1.0, 0.98, 0.94),
            sun_intensity: 0.72,
            ambient: 1.0,
            clear_color: wgpu::Color {
                r: 0.09,
                g: 0.10,
                b: 0.12,
                a: 1.0,
            },
        }
    }
}

/// Flat material: linear albedo only. Per-draw tint comes from `DrawCmd::tint`.
#[derive(Clone, Copy, Debug)]
pub struct FlatMaterial {
    pub base_color: Vec3,
}

impl Default for FlatMaterial {
    fn default() -> Self {
        Self {
            base_color: Vec3::new(0.72, 0.72, 0.72),
        }
    }
}

/// One vertex of an editor overlay line list.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct FlatLineVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

impl FlatLineVertex {
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<FlatLineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

/// A square 1 m editor grid on the XZ plane.
#[derive(Clone, Copy, Debug)]
pub struct FlatGrid {
    pub center: Vec3,
    /// Half the side length, in metres.
    pub half_extent_m: f32,
}

impl FlatGrid {
    pub fn new(center: Vec3, half_extent_m: f32) -> Self {
        Self {
            center,
            half_extent_m: half_extent_m.max(FLAT_GRID_SPACING_M),
        }
    }
}

/// Three coloured axis lines at `origin`, for the editor gizmo.
#[derive(Clone, Copy, Debug)]
pub struct AxisGizmo {
    pub origin: Vec3,
    pub length_m: f32,
}

/// Editor overlays drawn after the flat content. Empty by default: the game
/// path never constructs or draws these.
#[derive(Clone, Debug, Default)]
pub struct FlatOverlays {
    pub grid: Option<FlatGrid>,
    /// Selection outlines, one line box per AABB.
    pub selection: Vec<Aabb>,
    pub gizmo: Option<AxisGizmo>,
}

impl FlatOverlays {
    pub fn is_empty(&self) -> bool {
        self.grid.is_none() && self.selection.is_empty() && self.gizmo.is_none()
    }

    pub fn push_selection(&mut self, aabb: Aabb) {
        self.selection.push(aabb);
    }

    /// Appends every overlay as a line-list vertex pair.
    pub fn write_lines(&self, out: &mut Vec<FlatLineVertex>) {
        if let Some(grid) = self.grid {
            Self::push_grid(out, grid);
        }
        for &aabb in &self.selection {
            Self::push_aabb(out, aabb, [1.0, 0.55, 0.08, 1.0]);
        }
        if let Some(gizmo) = self.gizmo {
            Self::push_gizmo(out, gizmo);
        }
    }

    fn push_line(out: &mut Vec<FlatLineVertex>, a: Vec3, b: Vec3, color: [f32; 4]) {
        out.push(FlatLineVertex {
            pos: a.to_array(),
            color,
        });
        out.push(FlatLineVertex {
            pos: b.to_array(),
            color,
        });
    }

    fn push_grid(out: &mut Vec<FlatLineVertex>, grid: FlatGrid) {
        let steps = (grid.half_extent_m / FLAT_GRID_SPACING_M).round().max(1.0) as i32;
        // Lift by 2 cm: a single large ground plate interpolates its top face
        // with millimetre error at distance, so a sub-millimetre offset still
        // z-fights and breaks the lines into dashes.
        let y = grid.center.y + 0.02;
        // Emit one cell at a time. A 40 m line clipped across the near plane by
        // a software rasteriser produces stray fragments; 1 m segments stay
        // stable at every camera distance.
        for i in -steps..=steps {
            let offset = i as f32 * FLAT_GRID_SPACING_M;
            let color = if i % 10 == 0 {
                [0.30, 0.33, 0.38, 1.0]
            } else {
                [0.11, 0.12, 0.14, 1.0]
            };
            let on_x = grid.center.x + offset;
            let on_z = grid.center.z + offset;
            for j in -steps..steps {
                let from = j as f32 * FLAT_GRID_SPACING_M;
                let to = from + FLAT_GRID_SPACING_M;
                Self::push_line(
                    out,
                    Vec3::new(on_x, y, grid.center.z + from),
                    Vec3::new(on_x, y, grid.center.z + to),
                    color,
                );
                Self::push_line(
                    out,
                    Vec3::new(grid.center.x + from, y, on_z),
                    Vec3::new(grid.center.x + to, y, on_z),
                    color,
                );
            }
        }
    }

    fn push_aabb(out: &mut Vec<FlatLineVertex>, aabb: Aabb, color: [f32; 4]) {
        let mut corners = [Vec3::ZERO; 8];
        for (i, corner) in corners.iter_mut().enumerate() {
            *corner = Vec3::new(
                if i & 1 == 0 { aabb.min.x } else { aabb.max.x },
                if i & 2 == 0 { aabb.min.y } else { aabb.max.y },
                if i & 4 == 0 { aabb.min.z } else { aabb.max.z },
            );
        }
        const EDGES: [(usize, usize); 12] = [
            (0, 1),
            (2, 3),
            (4, 5),
            (6, 7),
            (0, 2),
            (1, 3),
            (4, 6),
            (5, 7),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ];
        for (a, b) in EDGES {
            Self::push_line(out, corners[a], corners[b], color);
        }
    }

    fn push_gizmo(out: &mut Vec<FlatLineVertex>, gizmo: AxisGizmo) {
        let len = gizmo.length_m.max(0.05);
        let o = gizmo.origin;
        Self::push_line(out, o, o + Vec3::X * len, [1.0, 0.10, 0.10, 1.0]);
        Self::push_line(out, o, o + Vec3::Y * len, [0.10, 1.0, 0.18, 1.0]);
        Self::push_line(out, o, o + Vec3::Z * len, [0.16, 0.38, 1.0, 1.0]);
    }
}

/// Content submitted to the flat pass. Mirrors the game draw list so callers do
/// not need a second scene representation.
pub struct FlatScene<'a> {
    pub draws: &'a [DrawCmd],
    pub meshes: &'a [GpuMesh],
    pub overlays: &'a FlatOverlays,
}

impl<'a> FlatScene<'a> {
    pub fn new(draws: &'a [DrawCmd], meshes: &'a [GpuMesh], overlays: &'a FlatOverlays) -> Self {
        Self {
            draws,
            meshes,
            overlays,
        }
    }
}

/// CPU-side counters for a flat pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlatStats {
    /// Draw commands with a valid non-empty mesh.
    pub world_draws: usize,
    /// `draw_indexed` batches after merging consecutive (material, mesh) runs.
    pub batches: usize,
    /// Overlay line vertices uploaded this frame.
    pub overlay_vertices: usize,
    /// Overlay draw calls (0 or 1).
    pub overlay_draws: usize,
    /// Triangles summed over every issued batch and its instances.
    pub tris: usize,
}

struct FlatMaterialGpu {
    _buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

#[derive(Clone, Copy)]
struct FlatBatch {
    mesh_id: usize,
    material_index: usize,
    first_instance: u32,
    instance_count: u32,
}

/// GPU resources of the flat editor path.
pub struct FlatRenderer {
    target_format: wgpu::TextureFormat,
    target_srgb: bool,
    frame_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    instance_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    frame_buf: wgpu::Buffer,
    frame_bg: wgpu::BindGroup,
    instances: InstanceBuffer,
    instance_bg: wgpu::BindGroup,
    materials: Vec<FlatMaterialGpu>,
    line_buf: wgpu::Buffer,
    line_capacity: usize,
    depth_view: Option<wgpu::TextureView>,
    depth_size: (u32, u32),
    instance_scratch: Vec<GpuInstanceData>,
    batches: Vec<FlatBatch>,
    line_scratch: Vec<FlatLineVertex>,
}

impl FlatRenderer {
    /// Builds the flat pipelines for `target_format`, which must be the
    /// adapter's configured surface format (BGRA and RGBA, UNORM and sRGB).
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        assert!(
            supports_target_format(target_format),
            "flat editor path does not support surface format {target_format:?}"
        );
        let target_srgb = target_is_srgb(target_format);

        let frame_entries = flat_layout_entries(0);
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flat_frame_bgl"),
            entries: &frame_entries,
        });
        let material_entries = flat_layout_entries(1);
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flat_material_bgl"),
            entries: &material_entries,
        });
        let instance_entries = flat_layout_entries(2);
        let instance_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flat_instance_bgl"),
            entries: &instance_entries,
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("flat_pl"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&material_layout),
                Some(&instance_layout),
            ],
            immediate_size: 0,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("flat_shader"),
            source: wgpu::ShaderSource::Wgsl(FLAT_SHADER_SRC.into()),
        });

        let depth_stencil = |write: bool| wgpu::DepthStencilState {
            format: FLAT_DEPTH_FORMAT,
            depth_write_enabled: Some(write),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("flat_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Vertex::layout())],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_stencil(true)),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("flat_line_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_line"),
                buffers: &[Some(FlatLineVertex::layout())],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_stencil(false)),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("flat_frame_u"),
            size: std::mem::size_of::<FlatFrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("flat_frame_bg"),
            layout: &frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buf.as_entire_binding(),
            }],
        });

        let instances = InstanceBuffer::new(device, "flat_instance_ssbo", 1024);
        let instance_bg = flat_instance_bind_group(device, &instance_layout, &instances.buffer);
        let line_capacity = 4096usize;
        let line_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("flat_overlay_lines"),
            size: (line_capacity * std::mem::size_of::<FlatLineVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut renderer = Self {
            target_format,
            target_srgb,
            frame_layout,
            material_layout,
            instance_layout,
            pipeline_layout,
            pipeline,
            line_pipeline,
            frame_buf,
            frame_bg,
            instances,
            instance_bg,
            materials: Vec::new(),
            line_buf,
            line_capacity,
            depth_view: None,
            depth_size: (0, 0),
            instance_scratch: Vec::with_capacity(256),
            batches: Vec::with_capacity(128),
            line_scratch: Vec::with_capacity(1024),
        };
        renderer.add_material(device, FlatMaterial::default());
        renderer
    }

    /// The surface format this flat path was built for.
    pub fn target_format(&self) -> wgpu::TextureFormat {
        self.target_format
    }

    pub fn target_srgb(&self) -> bool {
        self.target_srgb
    }

    pub fn depth_format(&self) -> wgpu::TextureFormat {
        FLAT_DEPTH_FORMAT
    }

    pub fn pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }

    pub fn line_pipeline(&self) -> &wgpu::RenderPipeline {
        &self.line_pipeline
    }

    pub fn pipeline_layout(&self) -> &wgpu::PipelineLayout {
        &self.pipeline_layout
    }

    /// Bind-group layout descriptors, in group order (frame, material, instance).
    pub fn bind_group_layouts(&self) -> [&wgpu::BindGroupLayout; 3] {
        [
            &self.frame_layout,
            &self.material_layout,
            &self.instance_layout,
        ]
    }

    /// The declared structure of the flat path. Shared with the structural test
    /// so layout and assertion cannot drift.
    pub fn binding_plan(&self) -> &'static [FlatBindingDesc] {
        &FLAT_BINDING_PLAN
    }

    pub fn bind_group_count(&self) -> usize {
        3
    }

    /// Registers a flat material and returns its id, used as `DrawCmd::material_id`.
    pub fn add_material(&mut self, device: &wgpu::Device, material: FlatMaterial) -> usize {
        let uniform = FlatMaterialUniform {
            base_color: [
                material.base_color.x,
                material.base_color.y,
                material.base_color.z,
                1.0,
            ],
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("flat_material_u"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("flat_material_bg"),
            layout: &self.material_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        self.materials.push(FlatMaterialGpu {
            _buffer: buffer,
            bind_group,
        });
        self.materials.len() - 1
    }

    pub fn material_count(&self) -> usize {
        self.materials.len()
    }

    /// Releases the cached depth attachment. Called on resize so repeated editor
    /// toggles/resizes cannot retain stale render targets.
    pub fn invalidate_target(&mut self) {
        self.depth_view = None;
        self.depth_size = (0, 0);
    }

    fn ensure_depth(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.depth_view.is_some() && self.depth_size == (width, height) {
            return;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("flat_depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FLAT_DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.depth_view = Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
        self.depth_size = (width, height);
    }

    /// Records one flat forward pass plus optional editor overlays.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        frame: &FlatFrame,
        scene: &FlatScene,
    ) -> FlatStats {
        let width = frame.size.0.max(1);
        let height = frame.size.1.max(1);
        self.ensure_depth(device, width, height);

        let view_proj = frame.camera.proj * frame.camera.view;
        let frame_u = FlatFrameUniform {
            view_proj: view_proj.to_cols_array_2d(),
            cam_pos: [
                frame.camera.pos.x,
                frame.camera.pos.y,
                frame.camera.pos.z,
                if self.target_srgb { 1.0 } else { 0.0 },
            ],
            sun_dir: [
                frame.sun_dir.x,
                frame.sun_dir.y,
                frame.sun_dir.z,
                frame.sun_intensity.max(0.0),
            ],
            sun_color: [
                frame.sun_color.x,
                frame.sun_color.y,
                frame.sun_color.z,
                frame.ambient.max(0.0),
            ],
        };
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame_u));

        self.instance_scratch.clear();
        self.batches.clear();
        for cmd in scene.draws {
            let Some(mesh) = scene.meshes.get(cmd.mesh_id) else {
                continue;
            };
            if mesh.index_count == 0 {
                continue;
            }
            let material_index = if cmd.material_id < self.materials.len() {
                cmd.material_id
            } else {
                0
            };
            let first_instance = self.instance_scratch.len() as u32;
            self.instance_scratch.push(GpuInstanceData {
                model: cmd.model.to_cols_array_2d(),
                tint_snow: [cmd.tint.x, cmd.tint.y, cmd.tint.z, 0.0],
            });
            match self.batches.last_mut() {
                Some(batch)
                    if batch.mesh_id == cmd.mesh_id && batch.material_index == material_index =>
                {
                    batch.instance_count += 1;
                }
                _ => self.batches.push(FlatBatch {
                    mesh_id: cmd.mesh_id,
                    material_index,
                    first_instance,
                    instance_count: 1,
                }),
            }
        }

        if self.instances.write(device, queue, &self.instance_scratch) {
            self.instance_bg =
                flat_instance_bind_group(device, &self.instance_layout, &self.instances.buffer);
        }

        self.line_scratch.clear();
        scene.overlays.write_lines(&mut self.line_scratch);
        if self.line_scratch.len() > self.line_capacity {
            let mut capacity = self.line_capacity.max(1);
            while capacity < self.line_scratch.len() {
                capacity *= 2;
            }
            self.line_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("flat_overlay_lines"),
                size: (capacity * std::mem::size_of::<FlatLineVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.line_capacity = capacity;
        }
        if !self.line_scratch.is_empty() {
            queue.write_buffer(&self.line_buf, 0, bytemuck::cast_slice(&self.line_scratch));
        }

        let depth_view = self
            .depth_view
            .as_ref()
            .expect("flat depth attachment created above");
        let batches = self.batches.len();
        let overlay_vertices = self.line_scratch.len();
        let tris: usize = self
            .batches
            .iter()
            .map(|batch| {
                (scene.meshes[batch.mesh_id].index_count as usize / 3)
                    * batch.instance_count as usize
            })
            .sum();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("flat_editor_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(frame.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if !self.batches.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.frame_bg, &[]);
                pass.set_bind_group(2, &self.instance_bg, &[]);
                let mut last_mesh = usize::MAX;
                let mut last_material = usize::MAX;
                for batch in &self.batches {
                    let mesh = &scene.meshes[batch.mesh_id];
                    if batch.material_index != last_material {
                        pass.set_bind_group(
                            1,
                            &self.materials[batch.material_index].bind_group,
                            &[],
                        );
                        last_material = batch.material_index;
                    }
                    if batch.mesh_id != last_mesh {
                        pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                        pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        last_mesh = batch.mesh_id;
                    }
                    pass.draw_indexed(
                        0..mesh.index_count,
                        0,
                        batch.first_instance..batch.first_instance + batch.instance_count,
                    );
                }
            }

            if !self.line_scratch.is_empty() {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_bind_group(0, &self.frame_bg, &[]);
                pass.set_vertex_buffer(0, self.line_buf.slice(..));
                pass.draw(0..self.line_scratch.len() as u32, 0..1);
            }
        }

        FlatStats {
            world_draws: self.instance_scratch.len(),
            batches,
            overlay_vertices,
            overlay_draws: usize::from(overlay_vertices > 0),
            tris,
        }
    }
}

/// Builds one group's layout entries from [`FLAT_BINDING_PLAN`], so the
/// structural test asserts the same data the real layouts are created from.
fn flat_layout_entries(group: u32) -> Vec<wgpu::BindGroupLayoutEntry> {
    FLAT_BINDING_PLAN
        .iter()
        .filter(|desc| desc.group == group)
        .map(|desc| wgpu::BindGroupLayoutEntry {
            binding: desc.binding,
            visibility: desc.visibility,
            ty: wgpu::BindingType::Buffer {
                ty: match desc.kind {
                    FlatBindingKind::Uniform => wgpu::BufferBindingType::Uniform,
                    FlatBindingKind::Storage => {
                        wgpu::BufferBindingType::Storage { read_only: true }
                    }
                },
                has_dynamic_offset: false,
                min_binding_size: match desc.kind {
                    FlatBindingKind::Uniform => None,
                    FlatBindingKind::Storage => {
                        wgpu::BufferSize::new(std::mem::size_of::<GpuInstanceData>() as u64)
                    }
                },
            },
            count: None,
        })
        .collect()
}

fn flat_instance_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("flat_instance_bg"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

/// Renders one flat frame into a fresh off-screen target and saves it as a PNG.
///
/// This is the test/screenshot harness entry: it allocates no surface, shadow
/// map, GI buffer, volume or post target. The target uses the renderer's
/// configured format, so BGRA and sRGB adapters exercise the same code path as
/// the interactive window.
pub fn capture_flat_frame(
    renderer: &mut FlatRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &FlatFrame,
    scene: &FlatScene,
    path: &Path,
) -> Result<FlatStats, String> {
    let width = frame.size.0.max(1);
    let height = frame.size.1.max(1);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("flat_capture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: renderer.target_format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("flat_capture_enc"),
    });
    let stats = renderer.draw(device, queue, &mut encoder, &view, frame, scene);
    queue.submit(std::iter::once(encoder.finish()));
    save_texture_png(
        device,
        queue,
        &texture,
        width,
        height,
        renderer.target_format(),
        path,
    )?;
    Ok(stats)
}

/// Copies a rendered texture to a staging buffer and writes it as an RGBA PNG.
pub fn save_texture_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    path: &Path,
) -> Result<(), String> {
    let unpadded_bpr = width * 4;
    let padded_bpr = unpadded_bpr.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("flat_capture_staging"),
        size: (padded_bpr * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("flat_capture_copy"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(std::iter::once(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    rx.recv()
        .map_err(|_| "flat capture channel closed".to_string())?
        .map_err(|e| format!("flat capture map failed: {e}"))?;

    let mapped = slice
        .get_mapped_range()
        .map_err(|e| format!("flat capture range failed: {e}"))?;
    let is_bgra = matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for row in 0..height as usize {
        let src =
            &mapped[row * padded_bpr as usize..row * padded_bpr as usize + unpadded_bpr as usize];
        let dst = &mut rgba[row * unpadded_bpr as usize..(row + 1) * unpadded_bpr as usize];
        dst.copy_from_slice(src);
        if is_bgra {
            for px in dst.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
    }
    drop(mapped);
    staging.unmap();

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create capture dir {}: {e}", parent.display()))?;
    }
    image::save_buffer(path, &rgba, width, height, image::ColorType::Rgba8)
        .map_err(|e| format!("save flat capture {}: {e}", path.display()))
}
