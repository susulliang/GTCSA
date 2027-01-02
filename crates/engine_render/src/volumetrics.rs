use crate::context::RenderContext;
use engine_core::Aabb;
use glam::{Vec2, Vec3};

pub const SMOKE_DIMS: [u32; 3] = [32, 16, 32];
pub const SMOKE_WORLD_SIZE: Vec3 = Vec3::new(24.0, 14.0, 24.0);

/// Remap of the weather-preset Henyey-Greenstein anisotropy to the effective
/// lobe used by the froxel pass. The presets keep a sharp forward lobe (sunset
/// 0.84); the shader scales it into the 0.5..0.6 band so sunset shafts stay
/// broad and readable instead of collapsing into a hot spot around the sun disc.
/// Mirrored by `FOG_PHASE_G_SCALE` / `FOG_PHASE_G_MAX` in
/// `assets/shaders/froxel_volumetrics.wgsl`.
pub const FOG_PHASE_G_SCALE: f32 = 0.66;
pub const FOG_PHASE_G_MAX: f32 = 0.62;

/// CPU mirror of the froxel shader's `phase_g` remap.
pub fn effective_phase_g(raw: f32) -> f32 {
    let raw = if raw.is_finite() { raw } else { 0.0 };
    (raw * FOG_PHASE_G_SCALE).clamp(0.0, FOG_PHASE_G_MAX)
}

/// Near-field distance (metres) kept crisp at sunset/dusk so street-level
/// silhouettes, hero characters, and foreground props retain sharp contrast.
pub const AERIAL_HAZE_NEAR_CLEAR_END_M: f32 = 45.0;

/// Distance band (metres) where Chongqing basin aerial haze ramps to its full
/// long-distance depth density.
pub const AERIAL_HAZE_BASIN_FAR_START_M: f32 = 120.0;
pub const AERIAL_HAZE_BASIN_FAR_END_M: f32 = 340.0;

/// Residual haze gain allowed inside `0..AERIAL_HAZE_NEAR_CLEAR_END_M` at dusk.
pub const SUNSET_AERIAL_HAZE_NEAR_FLOOR: f32 = 0.08;

/// Far-field basin depth multiplier applied beyond `AERIAL_HAZE_BASIN_FAR_START_M`.
pub const SUNSET_AERIAL_HAZE_BASIN_GAIN: f32 = 1.28;

/// Sunset/dusk aerial haze depth weight at `distance_m`.
/// Keeps the near field (`0..45 m`) crisp while smoothly enriching long-distance
/// basin depth across `45..340 m`.
pub fn aerial_haze_depth_gain(distance_m: f32, near_clear: f32) -> f32 {
    let d = if distance_m.is_finite() {
        distance_m.max(0.0)
    } else {
        0.0
    };
    let clear = if near_clear.is_finite() {
        near_clear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let near_base = (1.0 - clear).max(SUNSET_AERIAL_HAZE_NEAR_FLOOR);
    let mid_ramp = smoothstep(
        AERIAL_HAZE_NEAR_CLEAR_END_M,
        AERIAL_HAZE_BASIN_FAR_START_M,
        d,
    );
    let far_ramp = smoothstep(
        AERIAL_HAZE_BASIN_FAR_START_M,
        AERIAL_HAZE_BASIN_FAR_END_M,
        d,
    );
    let base = near_base + (1.0 - near_base) * mid_ramp;
    base + (SUNSET_AERIAL_HAZE_BASIN_GAIN - 1.0) * far_ramp
}

/// Refines sunset/dusk `(density, height_falloff, near_clear)` parameters so the
/// near field stays crisp (`near_clear` lifted toward `0.58`) while long-distance
/// basin depth retains rich atmospheric layering.
pub fn refine_sunset_aerial_haze(
    density: f32,
    height_falloff: f32,
    near_clear: f32,
    dusk_weight: f32,
) -> (f32, f32, f32) {
    let w = if dusk_weight.is_finite() {
        dusk_weight.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let d = if density.is_finite() {
        density.max(0.0)
    } else {
        0.0
    };
    let hf = if height_falloff.is_finite() {
        height_falloff.max(0.0)
    } else {
        0.0
    };
    let nc = if near_clear.is_finite() {
        near_clear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let crisp_near = nc + (nc.max(0.58) - nc) * w;
    let basin_density = d * (1.0 + 0.12 * w);
    let basin_falloff = hf * (1.0 - 0.14 * w);
    (basin_density, basin_falloff, crisp_near)
}

#[derive(Clone, Copy, Debug)]
struct BlastCloud {
    radius: f32,
    age: f32,
    duration: f32,
}

/// Froxel-integrated volumetric lighting + flood-filled 3D voxel smoke with bullet/explosion carving.
pub struct VolumetricSystem {
    pub smoke_tex: wgpu::Texture,
    pub smoke_view: wgpu::TextureView,
    pub smoke_voxels: Vec<f32>,
    pub solid_mask: Vec<bool>,
    pub active_center: Option<Vec3>,
    pub active_timer: f32,
    pub bounds_min: Vec3,
    blast_cloud: Option<BlastCloud>,
    pub pipeline: wgpu::RenderPipeline,
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub bind_group: Option<wgpu::BindGroup>,
    pub target_tex: wgpu::Texture,
    pub target_view: wgpu::TextureView,
}

impl VolumetricSystem {
    pub fn new(
        ctx: &RenderContext,
        frame_buf: &wgpu::Buffer,
        lights_buf: &wgpu::Buffer,
        depth_view: &wgpu::TextureView,
        csm_view: &wgpu::TextureView,
        csm_sampler: &wgpu::Sampler,
        linear_sampler: &wgpu::Sampler,
    ) -> Self {
        let n = (SMOKE_DIMS[0] * SMOKE_DIMS[1] * SMOKE_DIMS[2]) as usize;
        let smoke_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("smoke_3d_vol"),
            size: wgpu::Extent3d {
                width: SMOKE_DIMS[0],
                height: SMOKE_DIMS[1],
                depth_or_array_layers: SMOKE_DIMS[2],
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::R16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let smoke_view = smoke_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let (target_tex, target_view) = create_vol_target(&ctx.device, ctx.size.0, ctx.size.1);

        let bind_group_layout =
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("vol_bgl"),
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
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Storage { read_only: true },
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Depth,
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 3,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Depth,
                                view_dimension: wgpu::TextureViewDimension::D2Array,
                                multisampled: false,
                            },
                            count: None,
                        },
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
                                view_dimension: wgpu::TextureViewDimension::D3,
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

        let shader = ctx.load_shader_with_common(
            "froxel_vol",
            include_str!("../../../assets/shaders/froxel_volumetrics.wgsl"),
        );
        let pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("vol_pl"),
                bind_group_layouts: &[Some(&bind_group_layout)],
                immediate_size: 0,
            });
        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("vol_pipeline"),
                layout: Some(&pl),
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
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            });

        let mut sys = Self {
            smoke_tex,
            smoke_view,
            smoke_voxels: vec![0.0; n],
            solid_mask: vec![false; n],
            active_center: None,
            active_timer: 0.0,
            bounds_min: Vec3::ZERO,
            blast_cloud: None,
            pipeline,
            bind_group_layout,
            bind_group: None,
            target_tex,
            target_view,
        };
        sys.rebuild_bind_group(
            &ctx.device,
            frame_buf,
            lights_buf,
            depth_view,
            csm_view,
            csm_sampler,
            linear_sampler,
        );
        sys
    }

    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        w: u32,
        h: u32,
        frame_buf: &wgpu::Buffer,
        lights_buf: &wgpu::Buffer,
        depth_view: &wgpu::TextureView,
        csm_view: &wgpu::TextureView,
        csm_sampler: &wgpu::Sampler,
        linear_sampler: &wgpu::Sampler,
    ) {
        let (tex, view) = create_vol_target(device, w, h);
        self.target_tex = tex;
        self.target_view = view;
        self.rebuild_bind_group(
            device,
            frame_buf,
            lights_buf,
            depth_view,
            csm_view,
            csm_sampler,
            linear_sampler,
        );
    }

    fn rebuild_bind_group(
        &mut self,
        device: &wgpu::Device,
        frame_buf: &wgpu::Buffer,
        lights_buf: &wgpu::Buffer,
        depth_view: &wgpu::TextureView,
        csm_view: &wgpu::TextureView,
        csm_sampler: &wgpu::Sampler,
        linear_sampler: &wgpu::Sampler,
    ) {
        self.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vol_bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lights_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(csm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(csm_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.smoke_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(linear_sampler),
                },
            ],
        }));
    }

    pub fn deploy_smoke(&mut self, center: Vec3, duration: f32, occluders: &[Aabb]) {
        self.active_center = Some(center);
        self.active_timer = duration;
        self.bounds_min = center - SMOKE_WORLD_SIZE * 0.5;
        self.blast_cloud = None;
        self.smoke_voxels.fill(0.0);
        self.refresh_solid_mask(occluders);
        let seed_idx = self.voxel_index(SMOKE_DIMS[0] / 2, SMOKE_DIMS[1] / 2, SMOKE_DIMS[2] / 2);
        if !self.solid_mask[seed_idx] {
            self.smoke_voxels[seed_idx] = 1.0;
        }
    }

    /// Starts a shaped, rising impact plume in the same 3D field used by smoke
    /// grenades. The brief hot flash is supplied by the impact light; this field
    /// carries the expanding, turbulent smoke instead of a billboard sphere.
    pub fn deploy_blast_cloud(
        &mut self,
        center: Vec3,
        blast_radius: f32,
        duration: f32,
        occluders: &[Aabb],
    ) {
        let duration = duration.clamp(2.0, 16.0);
        self.active_center = Some(center);
        self.active_timer = duration;
        self.bounds_min =
            center - Vec3::new(SMOKE_WORLD_SIZE.x * 0.5, 3.0, SMOKE_WORLD_SIZE.z * 0.5);
        self.smoke_voxels.fill(0.0);
        self.blast_cloud = Some(BlastCloud {
            radius: blast_radius.clamp(1.0, 9.0),
            age: 0.0,
            duration,
        });
        self.refresh_solid_mask(occluders);
    }

    pub fn refresh_solid_mask(&mut self, occluders: &[Aabb]) {
        if self.active_center.is_none() {
            return;
        }
        let cell = SMOKE_WORLD_SIZE
            / Vec3::new(
                SMOKE_DIMS[0] as f32,
                SMOKE_DIMS[1] as f32,
                SMOKE_DIMS[2] as f32,
            );
        for z in 0..SMOKE_DIMS[2] {
            for y in 0..SMOKE_DIMS[1] {
                for x in 0..SMOKE_DIMS[0] {
                    let wp =
                        self.bounds_min + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * cell;
                    let idx = self.voxel_index(x, y, z);
                    self.solid_mask[idx] = occluders.iter().any(|b| b.contains_point(wp));
                    if self.solid_mask[idx] {
                        self.smoke_voxels[idx] = 0.0;
                    }
                }
            }
        }
    }

    /// Carves a cylindrical tunnel or spherical blast cavity out of active volumetric smoke.
    pub fn carve_segment(&mut self, a: Vec3, b: Vec3, radius: f32) {
        if self.active_center.is_none() {
            return;
        }
        let cell = SMOKE_WORLD_SIZE
            / Vec3::new(
                SMOKE_DIMS[0] as f32,
                SMOKE_DIMS[1] as f32,
                SMOKE_DIMS[2] as f32,
            );
        let ab = b - a;
        let len2 = ab.length_squared().max(1e-5);
        let r2 = radius * radius;
        for z in 0..SMOKE_DIMS[2] {
            for y in 0..SMOKE_DIMS[1] {
                for x in 0..SMOKE_DIMS[0] {
                    let idx = self.voxel_index(x, y, z);
                    if self.smoke_voxels[idx] <= 0.01 {
                        continue;
                    }
                    let wp =
                        self.bounds_min + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * cell;
                    let t = ((wp - a).dot(ab) / len2).clamp(0.0, 1.0);
                    let closest = a + ab * t;
                    if wp.distance_squared(closest) <= r2 {
                        self.smoke_voxels[idx] *= 0.08;
                    }
                }
            }
        }
    }

    pub fn step_and_upload(&mut self, queue: &wgpu::Queue, dt: f32) {
        let Some(center) = self.active_center else {
            return;
        };
        self.active_timer -= dt;
        if self.active_timer <= 0.0 {
            self.active_center = None;
            self.blast_cloud = None;
            self.smoke_voxels.fill(0.0);
            return;
        }

        if let Some(mut cloud) = self.blast_cloud {
            cloud.age += dt;
            self.blast_cloud = Some(cloud);
            self.fill_blast_cloud(center, cloud);
            self.upload_smoke(queue);
            return;
        }

        // Flood-fill diffusion from center respecting solid walls
        let [dx, dy, dz] = SMOKE_DIMS;
        let cell = SMOKE_WORLD_SIZE / Vec3::new(dx as f32, dy as f32, dz as f32);
        let mut next = self.smoke_voxels.clone();
        let fade = (self.active_timer / 3.0).clamp(0.0, 1.0);

        for z in 1..dz - 1 {
            for y in 1..dy - 1 {
                for x in 1..dx - 1 {
                    let idx = self.voxel_index(x, y, z);
                    if self.solid_mask[idx] {
                        next[idx] = 0.0;
                        continue;
                    }
                    let wp =
                        self.bounds_min + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * cell;
                    let dist = wp.distance(center + Vec3::Y * 1.1);
                    let max_r = 4.6;
                    if dist > max_r {
                        next[idx] *= 0.85;
                        continue;
                    }
                    let mut sum = self.smoke_voxels[idx] * 2.0;
                    let neighbors = [
                        self.voxel_index(x - 1, y, z),
                        self.voxel_index(x + 1, y, z),
                        self.voxel_index(x, y - 1, z),
                        self.voxel_index(x, y + 1, z),
                        self.voxel_index(x, y, z - 1),
                        self.voxel_index(x, y, z + 1),
                    ];
                    let mut open_n = 2.0f32;
                    for nidx in neighbors {
                        if !self.solid_mask[nidx] {
                            sum += self.smoke_voxels[nidx];
                            open_n += 1.0;
                        }
                    }
                    let avg = sum / open_n;
                    let source = if dist < 1.3 { 0.95 } else { 0.0 };
                    let target = (avg * 1.06 + source * 0.25).min(1.0) * fade;
                    next[idx] = self.smoke_voxels[idx]
                        + (target - self.smoke_voxels[idx]) * (dt * 5.0).min(1.0);
                }
            }
        }
        self.smoke_voxels = next;

        self.upload_smoke(queue);
    }

    fn fill_blast_cloud(&mut self, center: Vec3, cloud: BlastCloud) {
        let [dx, dy, dz] = SMOKE_DIMS;
        let cell = SMOKE_WORLD_SIZE / Vec3::new(dx as f32, dy as f32, dz as f32);
        let fade = (self.active_timer / (cloud.duration * 0.35)).clamp(0.0, 1.0);
        for z in 0..dz {
            for y in 0..dy {
                for x in 0..dx {
                    let idx = self.voxel_index(x, y, z);
                    if self.solid_mask[idx] {
                        self.smoke_voxels[idx] = 0.0;
                        continue;
                    }
                    let wp =
                        self.bounds_min + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * cell;
                    self.smoke_voxels[idx] =
                        blast_cloud_density(wp - center, cloud.age, cloud.radius) * fade;
                }
            }
        }
    }

    fn upload_smoke(&self, queue: &wgpu::Queue) {
        // Pack f32 -> f16 bits (u16) for R16Float upload
        let f16_bytes: Vec<u16> = self
            .smoke_voxels
            .iter()
            .map(|&v| f32_to_f16_bits(v))
            .collect();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.smoke_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&f16_bytes),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SMOKE_DIMS[0] * 2),
                rows_per_image: Some(SMOKE_DIMS[1]),
            },
            wgpu::Extent3d {
                width: SMOKE_DIMS[0],
                height: SMOKE_DIMS[1],
                depth_or_array_layers: SMOKE_DIMS[2],
            },
        );
    }

    fn voxel_index(&self, x: u32, y: u32, z: u32) -> usize {
        ((z * SMOKE_DIMS[1] + y) * SMOKE_DIMS[0] + x) as usize
    }
}

fn blast_cloud_density(relative: Vec3, age: f32, blast_radius: f32) -> f32 {
    let rise = (age * 0.42).min(4.2);
    let local = relative - Vec3::Y * (rise + blast_radius * 0.12);
    let spread = (blast_radius * 0.42 + age * 0.38).clamp(0.9, 8.5);
    let height = (blast_radius * 0.28 + age * 0.23).clamp(0.8, 5.4);

    let normalized = Vec3::new(local.x / spread, local.y / height, local.z / spread);
    let turbulence = (local.x * 0.73 + local.y * 0.51 + local.z * 0.37 + age * 1.8).sin();
    let radial = normalized.length() + turbulence * 0.16;
    let billow = 0.78 + 0.22 * (1.0 - turbulence.abs());
    let cap = 1.0 - smoothstep(0.58, 1.24, radial);

    // A narrow rising stem connects the low fireball to its wider smoke cap.
    let stem_radius = spread * 0.38;
    let stem_r = Vec2::new(local.x, local.z).length() / stem_radius.max(0.5);
    let stem_low = -blast_radius * 0.25;
    let stem_high = rise + height * 0.45;
    let stem_y = if relative.y < stem_low || relative.y > stem_high {
        0.0
    } else {
        1.0 - smoothstep(0.72, 1.18, stem_r)
    };
    (cap * billow.max(0.0) * 0.82 + stem_y * 0.36).clamp(0.0, 1.0)
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn create_vol_target(device: &wgpu::Device, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vol_target"),
        size: wgpu::Extent3d {
            width: (w / 2).max(1),
            height: (h / 2).max(1),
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

fn f32_to_f16_bits(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let mant = (bits >> 13) & 0x03FF;
    if exp <= 0 {
        sign
    } else if exp >= 31 {
        sign | 0x7C00
    } else {
        sign | ((exp as u16) << 10) | (mant as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blast_cloud_expands_and_lifts_over_time() {
        let early_edge = blast_cloud_density(Vec3::new(6.0, 0.0, 0.0), 0.0, 9.0);
        let late_edge = blast_cloud_density(Vec3::new(6.0, 4.4, 0.0), 8.0, 9.0);
        let lifted_cap = blast_cloud_density(Vec3::new(0.0, 3.0, 0.0), 8.0, 9.0);

        assert!(early_edge < 0.05, "early edge density={early_edge}");
        assert!(late_edge > 0.2, "late edge density={late_edge}");
        assert!(lifted_cap > 0.5, "lifted plume density={lifted_cap}");
    }

    #[test]
    fn sunset_fog_phase_lands_in_the_readable_band() {
        // Mirrors FogLook::SUNSET.phase_g (0.84) and the other preset values.
        let sunset = effective_phase_g(0.84);
        assert!(
            (0.50..=0.60).contains(&sunset),
            "sunset effective g={sunset}"
        );
        for raw in [0.0, 0.52, 0.60, 0.68, 0.84, 0.95, 2.0, -1.0, f32::NAN] {
            let g = effective_phase_g(raw);
            assert!(g.is_finite() && (0.0..=FOG_PHASE_G_MAX).contains(&g));
        }
        // Higher preset anisotropy still yields a higher effective lobe.
        assert!(effective_phase_g(0.84) > effective_phase_g(0.52));
    }

    #[test]
    fn sunset_aerial_haze_keeps_near_field_crisp_and_enriches_basin_depth() {
        let (_, _, crisp_near) = refine_sunset_aerial_haze(0.0046, 0.052, 0.38, 1.0);
        assert!(crisp_near >= 0.58, "crisp_near={crisp_near}");

        let g0 = aerial_haze_depth_gain(0.0, crisp_near);
        let g30 = aerial_haze_depth_gain(30.0, crisp_near);
        let g45 = aerial_haze_depth_gain(AERIAL_HAZE_NEAR_CLEAR_END_M, crisp_near);
        let g180 = aerial_haze_depth_gain(180.0, crisp_near);
        let g360 = aerial_haze_depth_gain(360.0, crisp_near);

        // Near field (0..45 m) stays flat and crisp.
        assert!((g0 - g30).abs() < 1e-6);
        assert!((g30 - g45).abs() < 1e-6);
        assert!(g45 <= 0.45, "near-field gain too hazy: {g45}");

        // Far basin depth ramps smoothly above 1.0.
        assert!(g180 > 1.0, "mid-far basin gain={g180}");
        assert!(g360 > g180 && (g360 - SUNSET_AERIAL_HAZE_BASIN_GAIN).abs() < 1e-5);

        // Sunset refinement lifts basin density and softens vertical falloff
        // while keeping day (dusk_weight = 0) untouched.
        let (day_d, day_hf, day_nc) = refine_sunset_aerial_haze(0.0032, 0.048, 0.28, 0.0);
        assert_eq!((day_d, day_hf, day_nc), (0.0032, 0.048, 0.28));
        let (dusk_d, dusk_hf, _) = refine_sunset_aerial_haze(0.0046, 0.052, 0.38, 1.0);
        assert!(dusk_d > 0.0046 && dusk_hf < 0.052);
    }

    #[test]
    fn blast_cloud_is_soft_and_bounded() {
        let center = blast_cloud_density(Vec3::ZERO, 1.0, 5.0);
        let outside = blast_cloud_density(Vec3::splat(40.0), 1.0, 5.0);
        assert!(center > 0.5 && center <= 1.0);
        assert_eq!(outside, 0.0);
        assert_eq!(SMOKE_DIMS, [32, 16, 32]);
    }
}
