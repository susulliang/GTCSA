use std::path::Path;
use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProceduralSurface {
    CleanConcrete,
    AncientStone,
    Plaster,
    SoilGrass,
    Asphalt,
    Foliage,
    Bark,
    Thatch,
    ContainerMetal,
    RustMetal,
    Water,
    ClothTarp,
}

pub struct PbrMaterial {
    pub bind_group: wgpu::BindGroup,
}

impl PbrMaterial {
    pub fn bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pbr_mat_layout"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                tex_entry(2),
            ],
        })
    }

    pub fn from_dir_or_solid(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        dir: Option<&Path>,
        fallback_rgb: Vec3,
        rough: f32,
        metallic: f32,
    ) -> Self {
        let albedo_tex = dir
            .and_then(|d| load_tex_from_candidates(device, queue, &[d.join("albedo.jpg"), d.join("albedo.png")], true))
            .unwrap_or_else(|| {
                let c = (fallback_rgb * 255.0).clamp(Vec3::ZERO, Vec3::splat(255.0));
                solid_tex(device, queue, "solid_alb", [c.x as u8, c.y as u8, c.z as u8, 255], true)
            });

        let normal_tex = dir
            .and_then(|d| load_tex_from_candidates(device, queue, &[d.join("normal.jpg"), d.join("normal.png")], false))
            .unwrap_or_else(|| solid_tex(device, queue, "flat_nrm", [128, 128, 255, 255], false));

        let arm_tex = dir
            .and_then(|d| load_tex_from_candidates(device, queue, &[d.join("rough.jpg"), d.join("rough.png")], false))
            .unwrap_or_else(|| {
                let r = (rough * 255.0).clamp(10.0, 255.0) as u8;
                let m = (metallic * 255.0).clamp(0.0, 255.0) as u8;
                solid_tex(device, queue, "solid_arm", [255, r, m, 255], false)
            });

        let av = albedo_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let nv = normal_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let rv = arm_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr_mat_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&av) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&nv) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&rv) },
            ],
        });

        Self { bind_group }
    }

    /// Generates a Matrix-lobby-inspired dark emerald-teal veined marble/ceramic slab PBR material.
    pub fn ceramic_tiles(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let sz = 256u32;
        let mut alb = vec![0u8; (sz * sz * 4) as usize];
        let mut nrm = vec![0u8; (sz * sz * 4) as usize];
        let mut arm = vec![0u8; (sz * sz * 4) as usize];

        for y in 0..sz {
            for x in 0..sz {
                let tx = x % 128;
                let ty = y % 64;
                let is_seam = tx < 2 || ty < 2;
                let i = ((y * sz + x) * 4) as usize;

                if is_seam {
                    alb[i..i + 4].copy_from_slice(&[18, 26, 24, 255]);
                    nrm[i..i + 4].copy_from_slice(&[128, 128, 255, 255]);
                    arm[i..i + 4].copy_from_slice(&[140, 210, 0, 255]);
                } else {
                    let h = x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263);
                    let grain = ((h ^ (h >> 13)).wrapping_mul(1274126177) & 0xFF) as f32 / 255.0;
                    let fx = x as f32 * 0.028;
                    let fy = y as f32 * 0.028;
                    let slab_mottle = ((fx * 1.7 + fy * 0.9).sin() * (fy * 2.1 - fx * 1.2).cos()) * 0.5 + 0.5;
                    let r = (28.0 + slab_mottle * 14.0 + grain * 8.0).min(255.0) as u8;
                    let g = (62.0 + slab_mottle * 24.0 + grain * 10.0).min(255.0) as u8;
                    let b = (52.0 + slab_mottle * 20.0 + grain * 9.0).min(255.0) as u8;
                    alb[i..i + 4].copy_from_slice(&[r, g, b, 255]);
                    let nx = if tx == 2 { 104 } else if tx == 127 { 152 } else { 128 };
                    let ny = if ty == 2 { 104 } else if ty == 63 { 152 } else { 128 };
                    nrm[i..i + 4].copy_from_slice(&[nx, ny, 250, 255]);
                    arm[i..i + 4].copy_from_slice(&[255, 48, 14, 255]);
                }
            }
        }

        let av = upload_rgba(device, queue, "ceramic_alb", sz, sz, &alb, true)
            .create_view(&wgpu::TextureViewDescriptor::default());
        let nv = upload_rgba(device, queue, "ceramic_nrm", sz, sz, &nrm, false)
            .create_view(&wgpu::TextureViewDescriptor::default());
        let rv = upload_rgba(device, queue, "ceramic_arm", sz, sz, &arm, false)
            .create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ceramic_mat_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&av) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&nv) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&rv) },
            ],
        });
        Self { bind_group }
    }

    /// Generates a clean, tileable procedural PBR material without repetitive polka-dot patterns.
    pub fn procedural_surface(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        surface: ProceduralSurface,
    ) -> Self {
        let sz = 256u32;
        let n = (sz * sz) as usize;
        let mut hmap = vec![0.5f32; n];
        let mut alb = vec![0u8; n * 4];
        let mut arm = vec![0u8; n * 4];

        let hash2 = |ix: i32, iy: i32, seed: u32| -> f32 {
            let x = (ix.rem_euclid(sz as i32) as u32).wrapping_mul(374761393);
            let y = (iy.rem_euclid(sz as i32) as u32).wrapping_mul(668265263);
            let mut h = x ^ y ^ seed.wrapping_mul(2246822519);
            h = (h ^ (h >> 13)).wrapping_mul(1274126177);
            ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
        };
        let smooth_noise = |fx: f32, fy: f32, period: i32, seed: u32| -> f32 {
            let x0 = fx.floor() as i32;
            let y0 = fy.floor() as i32;
            let tx = fx - fx.floor();
            let ty = fy - fy.floor();
            let sx = tx * tx * (3.0 - 2.0 * tx);
            let sy = ty * ty * (3.0 - 2.0 * ty);
            let p = period.max(1);
            let sample = |gx: i32, gy: i32| -> f32 {
                let wx = gx.rem_euclid(p) * (sz as i32 / p).max(1);
                let wy = gy.rem_euclid(p) * (sz as i32 / p).max(1);
                hash2(wx, wy, seed)
            };
            let a = sample(x0, y0);
            let b = sample(x0 + 1, y0);
            let c = sample(x0, y0 + 1);
            let d = sample(x0 + 1, y0 + 1);
            let ab = a + (b - a) * sx;
            let cd = c + (d - c) * sx;
            ab + (cd - ab) * sy
        };
        let fbm = |u: f32, v: f32, base_freq: i32, seed: u32| -> f32 {
            let mut acc = 0.0;
            let mut amp = 0.52;
            let mut freq = base_freq;
            for oct in 0..4 {
                acc += smooth_noise(u * freq as f32, v * freq as f32, freq, seed + oct * 31) * amp;
                freq *= 2;
                amp *= 0.5;
            }
            acc.clamp(0.0, 1.0)
        };

        for y in 0..sz {
            for x in 0..sz {
                let u = x as f32 / sz as f32;
                let v = y as f32 / sz as f32;
                let idx = (y * sz + x) as usize;
                let i4 = idx * 4;
                let n_coarse = fbm(u, v, 8, 17);
                let n_fine = fbm(u, v, 32, 91);
                let grit = hash2(x as i32, y as i32, 7);

                let (rgb, height, ao, rough, metal) = match surface {
                    ProceduralSurface::CleanConcrete => {
                        let h = n_coarse * 0.55 + n_fine * 0.35 + grit * 0.10;
                        let shade = 0.48 + h * 0.14;
                        (Vec3::new(shade, shade * 0.99, shade * 0.96), h * 0.35, 0.85 + h * 0.15, 0.84 + n_fine * 0.10, 0.0)
                    }
                    ProceduralSurface::AncientStone => {
                        let row = (v * 4.0).floor() as i32;
                        let stagger = if row % 2 == 0 { 0.0 } else { 0.5 };
                        let bx = ((u * 4.0 + stagger).fract() - 0.5).abs();
                        let by = ((v * 4.0).fract() - 0.5).abs();
                        let seam = ((0.49 - bx.max(by)) * 45.0).clamp(0.0, 1.0);
                        let block_var = hash2(row, (u * 4.0 + stagger).floor() as i32, 43) * 0.10;
                        let h = (n_coarse * 0.6 + n_fine * 0.4) * (0.35 + 0.65 * seam);
                        let c = Vec3::new(0.49, 0.45, 0.39) * (0.82 + h * 0.28 + block_var) * (0.72 + 0.28 * seam);
                        (c, h * 0.7, 0.65 + 0.35 * seam, 0.84 + (1.0 - n_fine) * 0.10, 0.0)
                    }
                    ProceduralSurface::Plaster => {
                        let h = n_coarse * 0.72 + n_fine * 0.22 + grit * 0.06;
                        let c = Vec3::new(0.68, 0.60, 0.50) * (0.88 + h * 0.20);
                        (c, h * 0.25, 0.90 + h * 0.10, 0.86 + n_fine * 0.08, 0.0)
                    }
                    ProceduralSurface::SoilGrass => {
                        let grass_mask = ((n_coarse - 0.40) * 3.0).clamp(0.0, 1.0);
                        let dirt = Vec3::new(0.32, 0.26, 0.19) * (0.8 + n_fine * 0.35);
                        let grass = Vec3::new(0.22, 0.33, 0.15) * (0.82 + n_fine * 0.32);
                        let c = dirt.lerp(grass, grass_mask);
                        let h = n_coarse * 0.4 + n_fine * 0.45 + grit * 0.15;
                        (c, h * 0.5, 0.80 + n_fine * 0.20, 0.92 + grit * 0.06, 0.0)
                    }
                    ProceduralSurface::Asphalt => {
                        let h = n_fine * 0.55 + grit * 0.45;
                        let shade = 0.18 + n_coarse * 0.05 + grit * 0.05;
                        (Vec3::new(shade, shade * 1.01, shade * 1.04), h * 0.30, 0.88 + n_fine * 0.12, 0.86 + grit * 0.08, 0.0)
                    }
                    ProceduralSurface::Foliage => {
                        let vein = ((u * 24.0 + v * 12.0).sin() * 0.5 + 0.5) * 0.18;
                        let h = n_coarse * 0.45 + n_fine * 0.40 + vein;
                        let c = Vec3::new(0.14, 0.31, 0.11) * (0.76 + h * 0.48);
                        (c, h * 0.45, 0.72 + h * 0.28, 0.76 + (1.0 - n_fine) * 0.14, 0.0)
                    }
                    ProceduralSurface::Bark => {
                        let ridge = fbm(u * 2.5, v * 0.45, 16, 123);
                        let h = ridge * 0.75 + n_fine * 0.25;
                        let c = Vec3::new(0.32, 0.24, 0.17) * (0.70 + h * 0.52);
                        (c, h * 0.85, 0.68 + h * 0.32, 0.90 + (1.0 - ridge) * 0.08, 0.0)
                    }
                    ProceduralSurface::Thatch => {
                        let reed = smooth_noise(u * 64.0, v * 8.0, 64, 55) * 0.7 + n_fine * 0.3;
                        let c = Vec3::new(0.55, 0.45, 0.26) * (0.74 + reed * 0.46);
                        (c, reed * 0.65, 0.74 + reed * 0.26, 0.92, 0.0)
                    }
                    ProceduralSurface::ContainerMetal => {
                        let wave = (u * std::f32::consts::TAU * 8.0).sin() * 0.5 + 0.5;
                        let wear = n_coarse * 0.6 + n_fine * 0.4;
                        let c = Vec3::new(0.22, 0.34, 0.38) * (0.82 + wave * 0.16 + wear * 0.12);
                        (c, wave * 0.70 + n_fine * 0.15, 0.82 + wave * 0.18, 0.46 + wear * 0.18, 0.64)
                    }
                    ProceduralSurface::RustMetal => {
                        let rust_patch = ((n_coarse - 0.52) * 4.0).clamp(0.0, 1.0);
                        let steel = Vec3::new(0.30, 0.31, 0.33);
                        let rust = Vec3::new(0.38, 0.22, 0.14);
                        let c = steel.lerp(rust, rust_patch) * (0.85 + n_fine * 0.25);
                        (c, n_fine * 0.45, 0.80 + n_fine * 0.20, 0.52 + rust_patch * 0.32, 0.72 * (1.0 - rust_patch * 0.5))
                    }
                    ProceduralSurface::Water => {
                        let rip = fbm(u, v, 12, 211) * 0.5 + fbm(u * 1.5, v * 1.5, 24, 307) * 0.5;
                        let c = Vec3::new(0.08, 0.24, 0.23) * (0.85 + rip * 0.30);
                        (c, rip * 0.35, 1.0, 0.10, 0.05)
                    }
                    ProceduralSurface::ClothTarp => {
                        let weave = (((x % 4) < 2) ^ ((y % 4) < 2)) as i32 as f32 * 0.12;
                        let h = n_coarse * 0.55 + n_fine * 0.25 + weave;
                        let c = Vec3::new(0.47, 0.43, 0.33) * (0.82 + h * 0.26);
                        (c, h * 0.30, 0.85 + n_fine * 0.15, 0.90, 0.0)
                    }
                };

                hmap[idx] = height;
                let r8 = (rgb.x.clamp(0.0, 1.0) * 255.0) as u8;
                let g8 = (rgb.y.clamp(0.0, 1.0) * 255.0) as u8;
                let b8 = (rgb.z.clamp(0.0, 1.0) * 255.0) as u8;
                alb[i4..i4 + 4].copy_from_slice(&[r8, g8, b8, 255]);
                arm[i4..i4 + 4].copy_from_slice(&[
                    (ao.clamp(0.0, 1.0) * 255.0) as u8,
                    (rough.clamp(0.06, 0.98) * 255.0) as u8,
                    (metal.clamp(0.0, 1.0) * 255.0) as u8,
                    255,
                ]);
            }
        }

        let mut nrm = vec![0u8; n * 4];
        let strength = 2.6f32;
        for y in 0..sz as i32 {
            for x in 0..sz as i32 {
                let sample_h = |sx: i32, sy: i32| -> f32 {
                    hmap[(sy.rem_euclid(sz as i32) as usize) * sz as usize + (sx.rem_euclid(sz as i32) as usize)]
                };
                let dx = (sample_h(x + 1, y) - sample_h(x - 1, y)) * strength;
                let dy = (sample_h(x, y + 1) - sample_h(x, y - 1)) * strength;
                let vn = Vec3::new(-dx, -dy, 1.0).normalize();
                let i4 = ((y as u32 * sz + x as u32) * 4) as usize;
                nrm[i4..i4 + 4].copy_from_slice(&[
                    ((vn.x * 0.5 + 0.5) * 255.0) as u8,
                    ((vn.y * 0.5 + 0.5) * 255.0) as u8,
                    ((vn.z * 0.5 + 0.5) * 255.0) as u8,
                    255,
                ]);
            }
        }

        let tag = format!("proc_{surface:?}");
        let av = upload_rgba(device, queue, &format!("{tag}_alb"), sz, sz, &alb, true)
            .create_view(&wgpu::TextureViewDescriptor::default());
        let nv = upload_rgba(device, queue, &format!("{tag}_nrm"), sz, sz, &nrm, false)
            .create_view(&wgpu::TextureViewDescriptor::default());
        let rv = upload_rgba(device, queue, &format!("{tag}_arm"), sz, sz, &arm, false)
            .create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&tag),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&av) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&nv) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&rv) },
            ],
        });
        Self { bind_group }
    }

    /// Creates a PBR material directly from decoded RGBA8 images (used by CS2 glTF/GLB importer).
    pub fn from_rgba_images(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        albedo: Option<(u32, u32, &[u8])>,
        normal: Option<(u32, u32, &[u8])>,
        arm: Option<(u32, u32, &[u8])>,
        fallback_rgb: Vec3,
        rough: f32,
        metallic: f32,
    ) -> Self {
        let av = albedo
            .map(|(w, h, d)| upload_rgba(device, queue, "cs2_alb", w, h, d, true))
            .unwrap_or_else(|| {
                let c = (fallback_rgb * 255.0).clamp(Vec3::ZERO, Vec3::splat(255.0));
                solid_tex(device, queue, "cs2_solid_alb", [c.x as u8, c.y as u8, c.z as u8, 255], true)
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let nv = normal
            .map(|(w, h, d)| upload_rgba(device, queue, "cs2_nrm", w, h, d, false))
            .unwrap_or_else(|| solid_tex(device, queue, "cs2_flat_nrm", [128, 128, 255, 255], false))
            .create_view(&wgpu::TextureViewDescriptor::default());
        let rv = arm
            .map(|(w, h, d)| upload_rgba(device, queue, "cs2_arm", w, h, d, false))
            .unwrap_or_else(|| {
                let r = (rough * 255.0).clamp(15.0, 255.0) as u8;
                let m = (metallic * 255.0).clamp(0.0, 255.0) as u8;
                solid_tex(device, queue, "cs2_solid_arm", [255, r, m, 255], false)
            })
            .create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cs2_mat_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&av) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&nv) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&rv) },
            ],
        });
        Self { bind_group }
    }

    /// Loads unpacked albedo/normal image files directly (used when workshop VPKs extract sidecar `.png` textures).
    pub fn from_image_files(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        albedo_path: &Path,
        normal_path: Option<&Path>,
        rough: f32,
        metallic: f32,
    ) -> Option<Self> {
        let alb_img = image::open(albedo_path).ok()?.to_rgba8();
        let (aw, ah) = alb_img.dimensions();
        let nrm_img = normal_path.and_then(|p| image::open(p).ok()).map(|i| {
            let rgba = i.to_rgba8();
            let (nw, nh) = rgba.dimensions();
            (nw, nh, rgba.into_raw())
        });
        Some(Self::from_rgba_images(
            device,
            queue,
            layout,
            Some((aw, ah, alb_img.as_raw())),
            nrm_img.as_ref().map(|(nw, nh, d)| (*nw, *nh, d.as_slice())),
            None,
            Vec3::ONE,
            rough,
            metallic,
        ))
    }

    /// Procedural soft radial glow-dot texture (`64x64`) with alpha cutout for crisp circular bullet sparks.
    pub fn spark_glow_dot(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let sz = 64u32;
        let mut alb = vec![0u8; (sz * sz * 4) as usize];
        for y in 0..sz {
            for x in 0..sz {
                let u = (x as f32 + 0.5) / sz as f32 - 0.5;
                let v = (y as f32 + 0.5) / sz as f32 - 0.5;
                let r = (u * u + v * v).sqrt() * 2.0; // 0 center .. 1 edge
                let glow = (1.0 - r).max(0.0).powf(1.35);
                let alpha = if r < 0.72 { 255 } else if r < 0.96 { ((1.0 - (r - 0.72) / 0.24) * 255.0) as u8 } else { 0 };
                let c = (glow * 255.0).clamp(0.0, 255.0) as u8;
                let idx = ((y * sz + x) * 4) as usize;
                alb[idx] = c;
                alb[idx + 1] = c;
                alb[idx + 2] = c;
                alb[idx + 3] = alpha;
            }
        }
        Self::from_rgba_images(
            device,
            queue,
            layout,
            Some((sz, sz, &alb)),
            None,
            None,
            Vec3::ONE,
            0.15,
            0.0,
        )
    }

    /// Procedural fake-3D parallax bullet-hole decal (`128x128`) with depth encoded in `arm.a` (`0=flush`, `255=deep`).
    /// `kind`: `0` = concrete/stone, `1` = metal, `2` = wood.
    pub fn bullet_hole_decal(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        kind: u8,
    ) -> Self {
        let sz = 128u32;
        let mut alb = vec![0u8; (sz * sz * 4) as usize];
        let mut nrm = vec![0u8; (sz * sz * 4) as usize];
        let mut arm = vec![0u8; (sz * sz * 4) as usize];

        for y in 0..sz {
            for x in 0..sz {
                let dx = (x as f32 + 0.5) / sz as f32 - 0.5;
                let dy = (y as f32 + 0.5) / sz as f32 - 0.5;
                let r = (dx * dx + dy * dy).sqrt() * 2.0; // 0..1 inside disc
                let ang = dy.atan2(dx);
                let jag = 1.0 + 0.16 * (ang * 7.0 + 0.4).sin() + 0.09 * (ang * 13.0 + 1.2).cos();
                let rn = r / jag;

                // Sharp radial spoke cracks
                let spoke = ((ang * 3.5 + 0.25).sin().abs().powf(14.0))
                    .max((ang * 5.0 - 0.7).cos().abs().powf(16.0));
                let crack = if rn > 0.34 && rn < 0.86 {
                    spoke * (1.0 - (rn - 0.34) / 0.52)
                } else {
                    0.0
                };

                let (dir_x, dir_y) = if r > 1e-4 { (dx / r, dy / r) } else { (0.0, 0.0) };

                let (rgb, alpha, depth_01, ao, rough, metal, nx, ny, nz) = if rn < 0.26 {
                    // Deep dark bullet cavity core
                    ([10u8, 10, 12], 255u8, 1.0f32, 16u8, 220u8, 0u8, -dir_x * 0.45, -dir_y * 0.45, 0.89f32)
                } else if rn < 0.52 {
                    // Steep bevel wall with material-specific chipped/sheared lip
                    let t = (rn - 0.26) / 0.26;
                    let d = 1.0 - t * 0.88;
                    let col = match kind {
                        1 => [
                            (120.0 + t * 75.0) as u8,
                            (125.0 + t * 78.0) as u8,
                            (135.0 + t * 82.0) as u8,
                        ],
                        2 => [
                            (95.0 + t * 75.0) as u8,
                            (70.0 + t * 58.0) as u8,
                            (45.0 + t * 40.0) as u8,
                        ],
                        _ => [
                            (70.0 + t * 88.0) as u8,
                            (68.0 + t * 84.0) as u8,
                            (65.0 + t * 78.0) as u8,
                        ],
                    };
                    let (rm, mt) = if kind == 1 { (80u8, 220u8) } else { (215u8, 0u8) };
                    let slope = 0.78 * (1.0 - t * 0.35);
                    (col, 255u8, d, (40.0 + t * 140.0) as u8, rm, mt, -dir_x * slope, -dir_y * slope, (1.0 - slope * slope).max(0.1).sqrt())
                } else if rn < 0.88 {
                    // Outer scorch ring + jagged radial hairline cracks
                    let t = (rn - 0.52) / 0.36;
                    let ring_a = ((1.0 - t * 1.15).max(0.0) * 0.75 + crack * 0.95).clamp(0.0, 1.0);
                    let a_u8 = if ring_a > 0.22 { 245u8 } else { 0u8 };
                    let dark = 1.0 - crack * 0.78;
                    let base_c = match kind {
                        1 => [42.0 * dark, 44.0 * dark, 48.0 * dark],
                        2 => [78.0 * dark, 58.0 * dark, 38.0 * dark],
                        _ => [58.0 * dark, 56.0 * dark, 54.0 * dark],
                    };
                    (
                        [base_c[0] as u8, base_c[1] as u8, base_c[2] as u8],
                        a_u8,
                        crack * 0.25,
                        (210.0 - crack * 140.0) as u8,
                        if kind == 1 { 120u8 } else { 225u8 },
                        if kind == 1 { 150u8 } else { 0u8 },
                        -dir_x * crack * 0.35,
                        -dir_y * crack * 0.35,
                        1.0f32,
                    )
                } else {
                    ([0, 0, 0], 0u8, 0.0f32, 255u8, 220u8, 0u8, 0.0f32, 0.0f32, 1.0f32)
                };

                let nlen = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-4);
                let idx = ((y * sz + x) * 4) as usize;
                alb[idx] = rgb[0];
                alb[idx + 1] = rgb[1];
                alb[idx + 2] = rgb[2];
                alb[idx + 3] = alpha;

                nrm[idx] = ((nx / nlen * 0.5 + 0.5) * 255.0) as u8;
                nrm[idx + 1] = ((ny / nlen * 0.5 + 0.5) * 255.0) as u8;
                nrm[idx + 2] = ((nz / nlen * 0.5 + 0.5) * 255.0) as u8;
                nrm[idx + 3] = 255;

                arm[idx] = ao;
                arm[idx + 1] = rough;
                arm[idx + 2] = metal;
                arm[idx + 3] = (depth_01 * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
        Self::from_rgba_images(
            device,
            queue,
            layout,
            Some((sz, sz, &alb)),
            Some((sz, sz, &nrm)),
            Some((sz, sz, &arm)),
            Vec3::ONE,
            0.7,
            0.0,
        )
    }
}

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

fn load_tex_from_candidates(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    paths: &[std::path::PathBuf],
    srgb: bool,
) -> Option<wgpu::Texture> {
    for p in paths {
        if let Ok(img) = image::open(p) {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            return Some(upload_rgba(device, queue, &p.to_string_lossy(), w, h, &rgba, srgb));
        }
    }
    None
}

fn solid_tex(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, rgba: [u8; 4], srgb: bool) -> wgpu::Texture {
    upload_rgba(device, queue, label, 1, 1, &rgba, srgb)
}

fn upload_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    w: u32,
    h: u32,
    data: &[u8],
    srgb: bool,
) -> wgpu::Texture {
    let format = if srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let levels = mip_level_count(w, h);
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: levels,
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
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        size,
    );

    // CPU mip chain. Without mips every minified surface (asphalt, distant neon
    // signs, building facades) aliases into sparkle/moiré; the previous single-level
    // textures made the whole city shimmer whenever the camera moved.
    if levels > 1 {
        let gamma = if srgb { Some(GammaTables::new()) } else { None };
        let mut src_w = w;
        let mut src_h = h;
        let mut src: Vec<u8> = data.to_vec();
        for level in 1..levels {
            let dst_w = (src_w / 2).max(1);
            let dst_h = (src_h / 2).max(1);
            let mut dst = vec![0u8; (dst_w * dst_h * 4) as usize];
            downsample_wrapped(&src, src_w, src_h, &mut dst, dst_w, dst_h, gamma.as_ref());
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &dst,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * dst_w),
                    rows_per_image: Some(dst_h),
                },
                wgpu::Extent3d { width: dst_w, height: dst_h, depth_or_array_layers: 1 },
            );
            src = dst;
            src_w = dst_w;
            src_h = dst_h;
        }
    }
    tex
}

fn mip_level_count(w: u32, h: u32) -> u32 {
    let max_dim = w.max(h).max(1);
    32 - max_dim.leading_zeros()
}

/// 8-bit sRGB transfer tables so gamma-correct box filtering stays cheap on the CPU.
struct GammaTables {
    to_linear: [f32; 256],
    to_encoded: Vec<u8>,
}

impl GammaTables {
    fn new() -> Self {
        let mut to_linear = [0.0f32; 256];
        for (i, slot) in to_linear.iter_mut().enumerate() {
            *slot = (i as f32 / 255.0).powf(2.2);
        }
        let mut to_encoded = vec![0u8; 4096];
        for (i, slot) in to_encoded.iter_mut().enumerate() {
            let lin = i as f32 / 4095.0;
            *slot = (lin.powf(1.0 / 2.2) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
        Self { to_linear, to_encoded }
    }

    #[inline]
    fn encode(&self, linear: f32) -> u8 {
        let idx = (linear.clamp(0.0, 1.0) * 4095.0 + 0.5) as usize;
        self.to_encoded[idx.min(4095)]
    }
}

/// Box-filter 2x2 downsample with wrap-around addressing, matching the Repeat sampler
/// so tileable procedural surfaces never seam at coarse mip levels.
fn downsample_wrapped(
    src: &[u8],
    sw: u32,
    sh: u32,
    dst: &mut [u8],
    dw: u32,
    dh: u32,
    gamma: Option<&GammaTables>,
) {
    let sw_i = sw as i32;
    let sh_i = sh as i32;
    for y in 0..dh {
        for x in 0..dw {
            let sx = (x * 2) as i32;
            let sy = (y * 2) as i32;
            let idx = |ix: i32, iy: i32| -> usize {
                (((iy.rem_euclid(sh_i)) * sw_i + ix.rem_euclid(sw_i)) * 4) as usize
            };
            let p = [idx(sx, sy), idx(sx + 1, sy), idx(sx, sy + 1), idx(sx + 1, sy + 1)];
            let out = ((y * dw + x) * 4) as usize;
            match gamma {
                Some(g) => {
                    for c in 0..3 {
                        let mut acc = 0.0f32;
                        for &pi in &p {
                            acc += g.to_linear[src[pi + c] as usize];
                        }
                        dst[out + c] = g.encode(acc * 0.25);
                    }
                }
                None => {
                    for c in 0..3 {
                        let acc: u32 = p.iter().map(|&pi| src[pi + c] as u32).sum();
                        dst[out + c] = (acc / 4) as u8;
                    }
                }
            }
            // Alpha stays linear (cutout masks / heights).
            let acc: u32 = p.iter().map(|&pi| src[pi + 3] as u32).sum();
            dst[out + 3] = (acc / 4) as u8;
        }
    }
}
