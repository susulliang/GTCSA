use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use engine_core::Aabb;

pub const PROBE_DIMS: [u32; 3] = [16, 4, 16];
pub const PROBE_CELL_SIZE: f32 = 6.0;
pub const PROBE_GRID_MIN: Vec3 = Vec3::new(-45.0, 1.0, -45.0);
pub const PROBE_COUNT: usize = (PROBE_DIMS[0] * PROBE_DIMS[1] * PROBE_DIMS[2]) as usize;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct ProbeSh {
    pub c0: [f32; 4],
    pub cx: [f32; 4],
    pub cy: [f32; 4],
    pub cz: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct LocalLightGpu {
    pub pos_radius: [f32; 4],
    pub color_int: [f32; 4],
}

/// CPU-amortized + GPU-evaluated 3D dynamic irradiance probe grid (L1 Spherical Harmonics).
pub struct DynamicGiSystem {
    pub probes: Vec<ProbeSh>,
    pub dirty: Vec<bool>,
    pub probe_buf: wgpu::Buffer,
    pub lights_buf: wgpu::Buffer,
    cursor: usize,
}

impl DynamicGiSystem {
    pub fn new(device: &wgpu::Device) -> Self {
        let probes = vec![ProbeSh::default(); PROBE_COUNT];
        let dirty = vec![true; PROBE_COUNT];
        let probe_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gi_probes_ssbo"),
            size: (PROBE_COUNT * std::mem::size_of::<ProbeSh>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("local_lights_ssbo"),
            size: (64 * std::mem::size_of::<LocalLightGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            probes,
            dirty,
            probe_buf,
            lights_buf,
            cursor: 0,
        }
    }

    pub fn invalidate_sphere(&mut self, center: Vec3, radius: f32) {
        let r2 = (radius + PROBE_CELL_SIZE).powi(2);
        for z in 0..PROBE_DIMS[2] {
            for y in 0..PROBE_DIMS[1] {
                for x in 0..PROBE_DIMS[0] {
                    let p = probe_world_pos(x, y, z);
                    if p.distance_squared(center) <= r2 {
                        let idx = probe_index(x, y, z);
                        self.dirty[idx] = true;
                    }
                }
            }
        }
    }

    /// Updates dirty probes + an amortized rolling slice each frame for shifting daylight & lights.
    pub fn update_and_upload(
        &mut self,
        queue: &wgpu::Queue,
        sun_dir: Vec3,
        sun_color: Vec3,
        sun_int: f32,
        sky_zenith: Vec3,
        sky_horizon: Vec3,
        occluders: &[Aabb],
        lights: &[LocalLightGpu],
    ) {
        let budget = 96;
        let mut updated = 0;

        // Priority pass for dirty probes (e.g. wall destroyed)
        for idx in 0..PROBE_COUNT {
            if self.dirty[idx] {
                self.recompute_probe(idx, sun_dir, sun_color, sun_int, sky_zenith, sky_horizon, occluders, lights);
                self.dirty[idx] = false;
                updated += 1;
                if updated >= budget * 2 {
                    break;
                }
            }
        }

        // Rolling amortized pass for continuous sun/weather shifts
        for _ in 0..budget {
            let idx = self.cursor;
            self.cursor = (self.cursor + 1) % PROBE_COUNT;
            self.recompute_probe(idx, sun_dir, sun_color, sun_int, sky_zenith, sky_horizon, occluders, lights);
        }

        queue.write_buffer(&self.probe_buf, 0, bytemuck::cast_slice(&self.probes));
        if !lights.is_empty() {
            let count = lights.len().min(64);
            queue.write_buffer(&self.lights_buf, 0, bytemuck::cast_slice(&lights[..count]));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn recompute_probe(
        &mut self,
        idx: usize,
        sun_dir: Vec3,
        sun_color: Vec3,
        sun_int: f32,
        sky_zenith: Vec3,
        sky_horizon: Vec3,
        occluders: &[Aabb],
        lights: &[LocalLightGpu],
    ) {
        let (x, y, z) = index_to_xyz(idx);
        let p = probe_world_pos(x, y, z);

        // 6-axis visibility test against static/destructible AABB occluders
        let dirs = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ];
        let mut c0 = Vec3::ZERO;
        let mut cx = Vec3::ZERO;
        let mut cy = Vec3::ZERO;
        let mut cz = Vec3::ZERO;

        let sun_vis = if is_ray_occluded(p, sun_dir.normalize_or_zero(), 32.0, occluders) {
            0.0
        } else {
            1.0
        };
        let sky_vis = if is_ray_occluded(p, Vec3::Y, 18.0, occluders) {
            0.12
        } else {
            1.0
        };

        for d in dirs {
            let hit = is_ray_occluded(p, d, 5.5, occluders);
            // Sky + snow ground bounce approximation
            let mut rad = if d.y > 0.1 {
                sky_zenith * (0.65 * sky_vis)
            } else if d.y < -0.1 {
                // Upward snow bounce when outdoors, warm concrete bounce indoors
                let snow_bounce = Vec3::new(0.62, 0.68, 0.78) * (sun_int * 0.22 * sun_vis + 0.18 * sky_vis);
                let indoor_bounce = Vec3::new(0.18, 0.16, 0.14);
                indoor_bounce.lerp(snow_bounce, sky_vis)
            } else {
                let side_sky = sky_horizon * (0.45 * sky_vis);
                let sun_bounce = sun_color * (sun_int * 0.18 * sun_vis * (d.dot(sun_dir).max(0.0) * 0.5 + 0.5));
                side_sky + sun_bounce
            };

            if hit {
                rad *= 0.45;
            }

            // Local lights indirect contribution
            for lt in lights.iter().take(16) {
                let lpos = Vec3::from_slice(&lt.pos_radius[..3]);
                let rad_l = lt.pos_radius[3];
                let to_l = lpos - p;
                let dist = to_l.length();
                if dist < rad_l * 1.35 && dist > 0.1 {
                    let ldir = to_l / dist;
                    let w = (1.0 - dist / (rad_l * 1.35)).powi(2) * (d.dot(ldir).max(0.0) * 0.7 + 0.3);
                    if !is_ray_occluded(p, ldir, dist - 0.2, occluders) {
                        let col = Vec3::from_slice(&lt.color_int[..3]) * lt.color_int[3];
                        rad += col * (w * 0.18);
                    }
                }
            }

            let weight = 1.0 / 6.0;
            c0 += rad * weight;
            cx += rad * (d.x * weight * 1.5);
            cy += rad * (d.y * weight * 1.5);
            cz += rad * (d.z * weight * 1.5);
        }

        self.probes[idx] = ProbeSh {
            c0: c0.extend(1.0).to_array(),
            cx: cx.extend(0.0).to_array(),
            cy: cy.extend(0.0).to_array(),
            cz: cz.extend(0.0).to_array(),
        };
    }
}

fn probe_index(x: u32, y: u32, z: u32) -> usize {
    ((z * PROBE_DIMS[1] + y) * PROBE_DIMS[0] + x) as usize
}

fn index_to_xyz(idx: usize) -> (u32, u32, u32) {
    let idx = idx as u32;
    let x = idx % PROBE_DIMS[0];
    let y = (idx / PROBE_DIMS[0]) % PROBE_DIMS[1];
    let z = idx / (PROBE_DIMS[0] * PROBE_DIMS[1]);
    (x, y, z)
}

fn probe_world_pos(x: u32, y: u32, z: u32) -> Vec3 {
    PROBE_GRID_MIN + Vec3::new(x as f32, y as f32, z as f32) * PROBE_CELL_SIZE
}

fn is_ray_occluded(origin: Vec3, dir: Vec3, max_dist: f32, occluders: &[Aabb]) -> bool {
    let inv = Vec3::new(
        if dir.x.abs() > 1e-5 { 1.0 / dir.x } else { 1e5 },
        if dir.y.abs() > 1e-5 { 1.0 / dir.y } else { 1e5 },
        if dir.z.abs() > 1e-5 { 1.0 / dir.z } else { 1e5 },
    );
    for box_aabb in occluders {
        let t1 = (box_aabb.min - origin) * inv;
        let t2 = (box_aabb.max - origin) * inv;
        let tmin = t1.min(t2).max_element();
        let tmax = t1.max(t2).min_element();
        if tmax >= tmin.max(0.05) && tmin < max_dist {
            return true;
        }
    }
    false
}
