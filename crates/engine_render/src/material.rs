use glam::Vec3;
use std::path::{Path, PathBuf};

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

/// Channel textures kept alive next to the bind group so the residency system
/// can swap a material between its low mips and its streamed high-resolution set
/// without reloading anything.
pub struct MaterialTextures {
    pub albedo: wgpu::Texture,
    pub normal: wgpu::Texture,
    pub arm: wgpu::Texture,
}

/// Neutral 1x1 stand-in for the optional packed surface mask. Presence (A) = 0
/// means "no mask", so the shader keeps the legacy wetness/emission behaviour.
pub const SURFACE_MASK_NEUTRAL: [u8; 4] = [255, 0, 255, 0];

/// Optional per-material packed mask shipped beside the albedo/normal/ARM set.
/// Channels: R = gutter/basin, G = cover/shelter, B = sign-letter emission,
/// A = presence. ARM alpha (height) is never repurposed for this.
pub const SURFACE_MASK_FILE: &str = "surface_mask.png";

/// Neutral texels bound at group(1) bindings 4..6 for every material that is
/// not loaded from `assets/textures/ground/`. The shader never samples them
/// while the ground flag (`u_ground.params.x`) is 0, but the bind group layout
/// is shared by every material, so the entries must always be present.
pub const GROUND_MACRO_NEUTRAL: [u8; 4] = [128, 128, 0, 255];
pub const GROUND_SEAMS_NEUTRAL: [u8; 4] = [0, 128, 255, 255];
pub const GROUND_HEIGHT_NEUTRAL: [u8; 4] = [255, 255, 255, 255];

/// Tile size (metres) used when a ground set directory is not listed in the
/// bake manifest. Matches the modal `tile_metres` of the shipped sets.
pub const GROUND_DEFAULT_TILE_METRES: f32 = 2.4;

/// Manifest emitted by `tools/bake_ground_textures.py` (Wave 0 contract). It is
/// baked in at compile time so `tile_metres` resolves deterministically without
/// runtime path lookup, exactly like the shader chunks are included.
const GROUND_TEXTURE_MANIFEST: &str = include_str!("../../../tools/fixtures/ground_textures.json");

#[derive(serde::Deserialize)]
struct GroundManifestFile {
    sets: Vec<GroundManifestEntry>,
}

#[derive(serde::Deserialize)]
struct GroundManifestEntry {
    name: String,
    tile_metres: f32,
}

/// World metres covered by one texture tile of a ground set (`<set_name>` is the
/// directory name under `assets/textures/ground/`). The shader projects world
/// XZ onto UV as `world_xz / tile_metres`, so this is the single source of
/// truth for that scale. Unknown sets fall back to [`GROUND_DEFAULT_TILE_METRES`].
pub fn ground_tile_metres(set_name: &str) -> f32 {
    static TILE_MAP: std::sync::OnceLock<std::collections::HashMap<String, f32>> =
        std::sync::OnceLock::new();
    let map = TILE_MAP.get_or_init(|| {
        serde_json::from_str::<GroundManifestFile>(GROUND_TEXTURE_MANIFEST)
            .map(|manifest| {
                manifest
                    .sets
                    .into_iter()
                    .map(|set| (set.name, set.tile_metres))
                    .collect()
            })
            .unwrap_or_default()
    });
    map.get(set_name)
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(GROUND_DEFAULT_TILE_METRES)
}

/// True when `dir` is a ground texture set directory (`assets/textures/ground/...`).
/// Accepts either path separator so Windows and POSIX paths behave identically,
/// and requires a path segment boundary so `textures/groundcover/...` is not
/// mistaken for the ground root.
pub fn is_ground_material_dir(dir: &Path) -> bool {
    let normalized = dir.to_string_lossy().replace('\\', "/");
    normalized.contains("textures/ground/") || normalized.ends_with("textures/ground")
}

/// Per-material ground stack: the three Wave 0 companion maps plus the small
/// uniform block that tells the shader this material is a ground surface and
/// how many world metres one texture tile spans.
pub struct GroundTextures {
    pub macro_map: wgpu::Texture,
    pub seams: wgpu::Texture,
    pub height: wgpu::Texture,
    /// `GroundParams { params: vec4<f32> }`; x = is_ground, y = tile_metres.
    pub params: wgpu::Buffer,
    pub tile_metres: f32,
}

/// Allocates and fills the 16-byte `u_ground` uniform block.
fn create_ground_params_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    is_ground: f32,
    tile_metres: f32,
) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ground_params"),
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut bytes = [0u8; 16];
    for (i, value) in [is_ground, tile_metres, 0.0f32, 0.0f32].iter().enumerate() {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    queue.write_buffer(&buffer, 0, &bytes);
    buffer
}

/// Shared bind-group builder for every material constructor. Bindings 4..7 are
/// the ground stack: real maps + flagged params for ground sets, neutral 1x1
/// texels + zero flag for every other material, so the layout stays identical.
#[allow(clippy::too_many_arguments)]
fn create_material_bind_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    label: &str,
    av: &wgpu::TextureView,
    nv: &wgpu::TextureView,
    rv: &wgpu::TextureView,
    mv: &wgpu::TextureView,
    ground: Option<&GroundTextures>,
) -> wgpu::BindGroup {
    let owned_neutral = if ground.is_none() {
        Some((
            solid_tex(
                device,
                queue,
                "neutral_ground_macro",
                GROUND_MACRO_NEUTRAL,
                false,
            ),
            solid_tex(
                device,
                queue,
                "neutral_ground_seams",
                GROUND_SEAMS_NEUTRAL,
                false,
            ),
            solid_tex(
                device,
                queue,
                "neutral_ground_height",
                GROUND_HEIGHT_NEUTRAL,
                false,
            ),
            create_ground_params_buffer(device, queue, 0.0, GROUND_DEFAULT_TILE_METRES),
        ))
    } else {
        None
    };
    let (macro_tex, seams_tex, height_tex, params_buf) = match ground {
        Some(g) => (&g.macro_map, &g.seams, &g.height, &g.params),
        None => {
            let n = owned_neutral.as_ref().expect("neutral ground resources");
            (&n.0, &n.1, &n.2, &n.3)
        }
    };
    let macro_view = macro_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let seams_view = seams_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let height_view = height_tex.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(av),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(nv),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(rv),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(mv),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&macro_view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&seams_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&height_view),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: params_buf.as_entire_binding(),
            },
        ],
    })
}

impl MaterialTextures {
    /// Builds a bind group over three channel textures plus the packed surface
    /// mask. When `mask` is `None` a 1x1 neutral stand-in is bound so the layout
    /// stays identical for every material and no shader permutation is needed.
    ///
    /// Kept with its original signature because the streaming residency rebuilds
    /// bind groups through this entry point; it binds neutral ground maps.
    pub fn bind_group(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        textures: &MaterialTextures,
        mask: Option<&wgpu::Texture>,
    ) -> wgpu::BindGroup {
        Self::bind_group_with_ground(device, queue, layout, textures, mask, None)
    }

    /// Same as [`Self::bind_group`] but binds the real ground stack when the
    /// material was loaded from `assets/textures/ground/`.
    pub fn bind_group_with_ground(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        textures: &MaterialTextures,
        mask: Option<&wgpu::Texture>,
        ground: Option<&GroundTextures>,
    ) -> wgpu::BindGroup {
        let av = textures
            .albedo
            .create_view(&wgpu::TextureViewDescriptor::default());
        let nv = textures
            .normal
            .create_view(&wgpu::TextureViewDescriptor::default());
        let rv = textures
            .arm
            .create_view(&wgpu::TextureViewDescriptor::default());
        let neutral;
        let mask_texture = match mask {
            Some(tex) => tex,
            None => {
                neutral = solid_tex(
                    device,
                    queue,
                    "neutral_surface_mask",
                    SURFACE_MASK_NEUTRAL,
                    false,
                );
                &neutral
            }
        };
        let mv = mask_texture.create_view(&wgpu::TextureViewDescriptor::default());
        create_material_bind_group(
            device,
            queue,
            layout,
            "pbr_mat_bg",
            &av,
            &nv,
            &rv,
            &mv,
            ground,
        )
    }
}

pub struct PbrMaterial {
    pub bind_group: wgpu::BindGroup,
    /// Retained channel textures for world materials; `None` for procedural /
    /// solid-colour materials.
    pub textures: Option<MaterialTextures>,
    /// Optional packed surface mask (R basin, G cover, B emission, A presence).
    /// `None` binds the neutral 1x1 stand-in and keeps the legacy shading path.
    pub mask: Option<wgpu::Texture>,
    /// Source texture directory, used by proximity texture streaming.
    pub source_dir: Option<PathBuf>,
    /// Alpha-blended draw (glass). The albedo texture's alpha channel supplies
    /// the opacity, the batch renders after the opaque pass with depth writes
    /// off. `false` for every opaque material.
    pub alpha_blend: bool,
    /// Albedo alpha is a cutout mask, not an opacity ramp: the fragment shader
    /// already discards below `0.45`, and this flag makes the CSM depth pass
    /// sample the same albedo and apply the same cutoff. Off for every material
    /// that has no authored alpha, so its shadow pass stays vertex-only.
    pub alpha_test: bool,
    /// Ground material stack (macro/seams/height + params) when the source dir
    /// is under `assets/textures/ground/`; `None` for every other material.
    pub ground: Option<GroundTextures>,
}

impl PbrMaterial {
    pub fn bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pbr_mat_layout"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                tex_entry(2),
                tex_entry(3),
                // v0.3.1 ground stack: macro variation, seam mask, height, params.
                tex_entry(4),
                tex_entry(5),
                tex_entry(6),
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
            ],
        })
    }

    /// True for materials loaded from `assets/textures/ground/`.
    pub fn is_ground(&self) -> bool {
        self.ground.is_some()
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
        Self::build_from_dir(
            device,
            queue,
            layout,
            dir,
            fallback_rgb,
            rough,
            metallic,
            None,
        )
    }

    /// Builds a proximity-streamable world material.
    ///
    /// The bind group starts on `low_size` (128 texel) mipmapped channel sets —
    /// the always-resident `LowMip` state — and the texture directory is recorded
    /// so the residency system can promote it to a streamed high-resolution set
    /// when the camera comes within `high_res_tex_radius`. Register the result
    /// through `Renderer::add_streaming_material`.
    pub fn from_dir_streaming(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        dir: Option<&Path>,
        fallback_rgb: Vec3,
        rough: f32,
        metallic: f32,
        low_size: u32,
    ) -> Self {
        Self::build_from_dir(
            device,
            queue,
            layout,
            dir,
            fallback_rgb,
            rough,
            metallic,
            Some(low_size.clamp(8, 512)),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_from_dir(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        dir: Option<&Path>,
        fallback_rgb: Vec3,
        rough: f32,
        metallic: f32,
        max_size: Option<u32>,
    ) -> Self {
        // Ground sets under `assets/textures/ground/` get the full ground stack
        // (macro/seams/height + per-material params). Their source maps are only
        // 512 px, and the streaming residency rebuild only carries the 3 base
        // channels, so ground materials bypass the low-mip/streaming path and
        // stay resident at full resolution with all companion maps bound.
        let is_ground = dir.is_some_and(is_ground_material_dir);
        let max_size = if is_ground { None } else { max_size };
        let albedo_tex = dir
            .and_then(|d| {
                load_tex_from_candidates(
                    device,
                    queue,
                    &[d.join("albedo.jpg"), d.join("albedo.png")],
                    true,
                    max_size,
                )
            })
            .unwrap_or_else(|| {
                let c = (fallback_rgb * 255.0).clamp(Vec3::ZERO, Vec3::splat(255.0));
                solid_tex(
                    device,
                    queue,
                    "solid_alb",
                    [c.x as u8, c.y as u8, c.z as u8, 255],
                    true,
                )
            });

        // A multi-family atlas has no normal/ARM of its own beside the albedo, so
        // the far path used to bind a flat normal and one fixed roughness for
        // every family. Compose the real per-family channels instead and report
        // any family that still has to fall back (v0.2.7 A2 defect 1).
        let atlas_channels = dir.filter(|d| facade_atlas_manifest(d).is_some()).map(|d| {
            // 512 gives 128 px cells: the far path only needs the LowMip
            // companions, and composing 12 of them costs a fraction of the 1K
            // decode the near bind already pays for.
            let grid = image::image_dimensions(d.join("albedo.jpg"))
                .map(|(w, h)| w.max(h).min(512))
                .unwrap_or(512);
            let channels = facade_atlas_channels(d, grid, arm_fallback_texel(rough, metallic));
            for failure in channels.qa_failures() {
                eprintln!("[materials-qa] far atlas channel fallback: {failure}");
            }
            println!(
                "[materials] far atlas channels from {}: normal {}/{} families, ARM {}/{} families, cell {} px",
                d.display(),
                channels.tiled_family_count("normal"),
                channels.families.len(),
                channels.tiled_family_count("arm"),
                channels.families.len(),
                channels.cell
            );
            channels
        });

        let normal_tex = atlas_channels
            .as_ref()
            .and_then(|channels| channels.normal.as_ref())
            .map(|map| {
                upload_rgba(
                    device,
                    queue,
                    "atlas_nrm",
                    map.width(),
                    map.height(),
                    map.as_raw(),
                    false,
                )
            })
            .or_else(|| {
                dir.and_then(|d| {
                    load_tex_from_candidates(
                        device,
                        queue,
                        &[d.join("normal.jpg"), d.join("normal.png")],
                        false,
                        max_size,
                    )
                })
            })
            .unwrap_or_else(|| solid_tex(device, queue, "flat_nrm", [128, 128, 255, 255], false));

        let arm_tex = atlas_channels
            .as_ref()
            .and_then(|channels| channels.arm.as_ref())
            .map(|map| {
                upload_rgba(
                    device,
                    queue,
                    "atlas_arm",
                    map.width(),
                    map.height(),
                    map.as_raw(),
                    false,
                )
            })
            .or_else(|| {
                dir.and_then(|d| {
                    load_tex_from_candidates(
                        device,
                        queue,
                        &[d.join("rough.jpg"), d.join("rough.png")],
                        false,
                        max_size,
                    )
                })
            })
            .unwrap_or_else(|| {
                let r = (rough * 255.0).clamp(10.0, 255.0) as u8;
                let m = (metallic * 255.0).clamp(0.0, 255.0) as u8;
                solid_tex(device, queue, "solid_arm", [255, r, m, 255], false)
            });

        let mask = dir
            .and_then(|d| load_surface_mask(device, queue, &d.join(SURFACE_MASK_FILE), max_size));

        let ground = dir.filter(|d| is_ground_material_dir(d)).map(|d| {
            let set_name = d
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let tile_metres = ground_tile_metres(set_name);
            let macro_map = load_tex_from_candidates(
                device,
                queue,
                &[d.join("macro.png"), d.join("macro.jpg")],
                false,
                max_size,
            )
            .unwrap_or_else(|| {
                solid_tex(
                    device,
                    queue,
                    "neutral_ground_macro",
                    GROUND_MACRO_NEUTRAL,
                    false,
                )
            });
            let seams = load_tex_from_candidates(
                device,
                queue,
                &[d.join("seams.png"), d.join("seams.jpg")],
                false,
                max_size,
            )
            .unwrap_or_else(|| {
                solid_tex(
                    device,
                    queue,
                    "neutral_ground_seams",
                    GROUND_SEAMS_NEUTRAL,
                    false,
                )
            });
            let height = load_tex_from_candidates(
                device,
                queue,
                &[d.join("height.png"), d.join("height.jpg")],
                false,
                max_size,
            )
            .unwrap_or_else(|| {
                solid_tex(
                    device,
                    queue,
                    "neutral_ground_height",
                    GROUND_HEIGHT_NEUTRAL,
                    false,
                )
            });
            let params = create_ground_params_buffer(device, queue, 1.0, tile_metres);
            GroundTextures {
                macro_map,
                seams,
                height,
                params,
                tile_metres,
            }
        });

        let textures = MaterialTextures {
            albedo: albedo_tex,
            normal: normal_tex,
            arm: arm_tex,
        };
        let bind_group = MaterialTextures::bind_group_with_ground(
            device,
            queue,
            layout,
            &textures,
            mask.as_ref(),
            ground.as_ref(),
        );
        let streamable = ground.is_none();
        Self {
            bind_group,
            textures: if streamable { Some(textures) } else { None },
            mask,
            source_dir: if streamable {
                dir.map(Path::to_path_buf)
            } else {
                None
            },
            alpha_blend: false,
            alpha_test: false,
            ground,
        }
    }

    /// Marks the material as alpha-blended glass. Chainable so a caller can opt
    /// in without a second constructor.
    pub fn with_alpha_blend(mut self) -> Self {
        self.alpha_blend = true;
        self
    }

    /// Marks the material as a masked cutout (leaf cards, hedge sprigs): the
    /// colour pass keeps its `< 0.45` discard, and the CSM pass samples the same
    /// albedo with the same cutoff instead of casting the whole card quad.
    pub fn with_alpha_test(mut self) -> Self {
        self.alpha_test = true;
        self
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
                    let slab_mottle =
                        ((fx * 1.7 + fy * 0.9).sin() * (fy * 2.1 - fx * 1.2).cos()) * 0.5 + 0.5;
                    let r = (28.0 + slab_mottle * 14.0 + grain * 8.0).min(255.0) as u8;
                    let g = (62.0 + slab_mottle * 24.0 + grain * 10.0).min(255.0) as u8;
                    let b = (52.0 + slab_mottle * 20.0 + grain * 9.0).min(255.0) as u8;
                    alb[i..i + 4].copy_from_slice(&[r, g, b, 255]);
                    let nx = if tx == 2 {
                        104
                    } else if tx == 127 {
                        152
                    } else {
                        128
                    };
                    let ny = if ty == 2 {
                        104
                    } else if ty == 63 {
                        152
                    } else {
                        128
                    };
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
        let neutral_mask = solid_tex(
            device,
            queue,
            "neutral_surface_mask",
            SURFACE_MASK_NEUTRAL,
            false,
        );
        let mv = neutral_mask.create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = create_material_bind_group(
            device,
            queue,
            layout,
            "ceramic_mat_bg",
            &av,
            &nv,
            &rv,
            &mv,
            None,
        );
        Self {
            bind_group,
            textures: None,
            mask: None,
            source_dir: None,
            alpha_blend: false,
            alpha_test: false,
            ground: None,
        }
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
                        (
                            Vec3::new(shade, shade * 0.99, shade * 0.96),
                            h * 0.35,
                            0.85 + h * 0.15,
                            0.84 + n_fine * 0.10,
                            0.0,
                        )
                    }
                    ProceduralSurface::AncientStone => {
                        let row = (v * 4.0).floor() as i32;
                        let stagger = if row % 2 == 0 { 0.0 } else { 0.5 };
                        let bx = ((u * 4.0 + stagger).fract() - 0.5).abs();
                        let by = ((v * 4.0).fract() - 0.5).abs();
                        let seam = ((0.49 - bx.max(by)) * 45.0).clamp(0.0, 1.0);
                        let block_var = hash2(row, (u * 4.0 + stagger).floor() as i32, 43) * 0.10;
                        let h = (n_coarse * 0.6 + n_fine * 0.4) * (0.35 + 0.65 * seam);
                        let c = Vec3::new(0.49, 0.45, 0.39)
                            * (0.82 + h * 0.28 + block_var)
                            * (0.72 + 0.28 * seam);
                        (
                            c,
                            h * 0.7,
                            0.65 + 0.35 * seam,
                            0.84 + (1.0 - n_fine) * 0.10,
                            0.0,
                        )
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
                        (
                            Vec3::new(shade, shade * 1.01, shade * 1.04),
                            h * 0.30,
                            0.88 + n_fine * 0.12,
                            0.86 + grit * 0.08,
                            0.0,
                        )
                    }
                    ProceduralSurface::Foliage => {
                        let vein = ((u * 24.0 + v * 12.0).sin() * 0.5 + 0.5) * 0.18;
                        let h = n_coarse * 0.45 + n_fine * 0.40 + vein;
                        let c = Vec3::new(0.14, 0.31, 0.11) * (0.76 + h * 0.48);
                        (
                            c,
                            h * 0.45,
                            0.72 + h * 0.28,
                            0.76 + (1.0 - n_fine) * 0.14,
                            0.0,
                        )
                    }
                    ProceduralSurface::Bark => {
                        let ridge = fbm(u * 2.5, v * 0.45, 16, 123);
                        let h = ridge * 0.75 + n_fine * 0.25;
                        let c = Vec3::new(0.32, 0.24, 0.17) * (0.70 + h * 0.52);
                        (
                            c,
                            h * 0.85,
                            0.68 + h * 0.32,
                            0.90 + (1.0 - ridge) * 0.08,
                            0.0,
                        )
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
                        (
                            c,
                            wave * 0.70 + n_fine * 0.15,
                            0.82 + wave * 0.18,
                            0.46 + wear * 0.18,
                            0.64,
                        )
                    }
                    ProceduralSurface::RustMetal => {
                        let rust_patch = ((n_coarse - 0.52) * 4.0).clamp(0.0, 1.0);
                        let steel = Vec3::new(0.30, 0.31, 0.33);
                        let rust = Vec3::new(0.38, 0.22, 0.14);
                        let c = steel.lerp(rust, rust_patch) * (0.85 + n_fine * 0.25);
                        (
                            c,
                            n_fine * 0.45,
                            0.80 + n_fine * 0.20,
                            0.52 + rust_patch * 0.32,
                            0.72 * (1.0 - rust_patch * 0.5),
                        )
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
                    hmap[(sy.rem_euclid(sz as i32) as usize) * sz as usize
                        + (sx.rem_euclid(sz as i32) as usize)]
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
        let neutral_mask = solid_tex(
            device,
            queue,
            "neutral_surface_mask",
            SURFACE_MASK_NEUTRAL,
            false,
        );
        let mv = neutral_mask.create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group =
            create_material_bind_group(device, queue, layout, &tag, &av, &nv, &rv, &mv, None);
        Self {
            bind_group,
            textures: None,
            mask: None,
            source_dir: None,
            alpha_blend: false,
            alpha_test: false,
            ground: None,
        }
    }

    /// Creates a PBR material directly from decoded RGBA8 images (used by CS2 glTF/GLB importer).
    #[allow(clippy::too_many_arguments)]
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
        Self::from_rgba_images_masked(
            device,
            queue,
            layout,
            albedo,
            normal,
            arm,
            None,
            fallback_rgb,
            rough,
            metallic,
        )
    }

    /// Same as [`Self::from_rgba_images`] plus an optional packed surface mask
    /// (R basin, G cover, B sign-letter emission; alpha is forced to 255 to mark
    /// presence). Passing `None` is the legacy material.
    #[allow(clippy::too_many_arguments)]
    pub fn from_rgba_images_masked(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        albedo: Option<(u32, u32, &[u8])>,
        normal: Option<(u32, u32, &[u8])>,
        arm: Option<(u32, u32, &[u8])>,
        mask: Option<(u32, u32, &[u8])>,
        fallback_rgb: Vec3,
        rough: f32,
        metallic: f32,
    ) -> Self {
        let max_dim = direct_tex_max_dim();
        let av = albedo
            .map(|(w, h, d)| upload_rgba_capped(device, queue, "cs2_alb", w, h, d, true, max_dim))
            .unwrap_or_else(|| {
                let c = (fallback_rgb * 255.0).clamp(Vec3::ZERO, Vec3::splat(255.0));
                solid_tex(
                    device,
                    queue,
                    "cs2_solid_alb",
                    [c.x as u8, c.y as u8, c.z as u8, 255],
                    true,
                )
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let nv = normal
            .map(|(w, h, d)| upload_rgba_capped(device, queue, "cs2_nrm", w, h, d, false, max_dim))
            .unwrap_or_else(|| {
                solid_tex(device, queue, "cs2_flat_nrm", [128, 128, 255, 255], false)
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let rv = arm
            .map(|(w, h, d)| upload_rgba_capped(device, queue, "cs2_arm", w, h, d, false, max_dim))
            .unwrap_or_else(|| {
                let r = (rough * 255.0).clamp(15.0, 255.0) as u8;
                let m = (metallic * 255.0).clamp(0.0, 255.0) as u8;
                solid_tex(device, queue, "cs2_solid_arm", [255, r, m, 255], false)
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mask_tex = mask.and_then(|(w, h, d)| {
            surface_mask_rgba(w, h, d).map(|rgba| {
                upload_rgba_capped(
                    device,
                    queue,
                    "cs2_surface_mask",
                    w,
                    h,
                    &rgba,
                    false,
                    max_dim,
                )
            })
        });
        let mv = match &mask_tex {
            Some(tex) => tex.create_view(&wgpu::TextureViewDescriptor::default()),
            None => solid_tex(
                device,
                queue,
                "neutral_surface_mask",
                SURFACE_MASK_NEUTRAL,
                false,
            )
            .create_view(&wgpu::TextureViewDescriptor::default()),
        };

        let bind_group = create_material_bind_group(
            device,
            queue,
            layout,
            "cs2_mat_bg",
            &av,
            &nv,
            &rv,
            &mv,
            None,
        );
        Self {
            bind_group,
            textures: None,
            mask: mask_tex,
            source_dir: None,
            alpha_blend: false,
            alpha_test: false,
            ground: None,
        }
    }

    /// Replaces the packed surface mask on a texture-backed material. Returns
    /// `false` (and leaves the material untouched) for procedural materials or a
    /// buffer whose length does not match `w * h * 4`.
    pub fn set_surface_mask(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        w: u32,
        h: u32,
        data: &[u8],
    ) -> bool {
        let Some(rgba) = surface_mask_rgba(w, h, data) else {
            return false;
        };
        let Some(textures) = self.textures.as_ref() else {
            return false;
        };
        let tex = upload_rgba(device, queue, "surface_mask", w, h, &rgba, false);
        self.bind_group = MaterialTextures::bind_group_with_ground(
            device,
            queue,
            layout,
            textures,
            Some(&tex),
            self.ground.as_ref(),
        );
        self.mask = Some(tex);
        true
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
                let alpha = if r < 0.72 {
                    255
                } else if r < 0.96 {
                    ((1.0 - (r - 0.72) / 0.24) * 255.0) as u8
                } else {
                    0
                };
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

                let (dir_x, dir_y) = if r > 1e-4 {
                    (dx / r, dy / r)
                } else {
                    (0.0, 0.0)
                };

                let (rgb, alpha, depth_01, ao, rough, metal, nx, ny, nz) = if rn < 0.26 {
                    // Deep dark bullet cavity core
                    (
                        [10u8, 10, 12],
                        255u8,
                        1.0f32,
                        16u8,
                        220u8,
                        0u8,
                        -dir_x * 0.45,
                        -dir_y * 0.45,
                        0.89f32,
                    )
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
                    let (rm, mt) = if kind == 1 {
                        (80u8, 220u8)
                    } else {
                        (215u8, 0u8)
                    };
                    let slope = 0.78 * (1.0 - t * 0.35);
                    (
                        col,
                        255u8,
                        d,
                        (40.0 + t * 140.0) as u8,
                        rm,
                        mt,
                        -dir_x * slope,
                        -dir_y * slope,
                        (1.0 - slope * slope).max(0.1).sqrt(),
                    )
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
                    (
                        [0, 0, 0],
                        0u8,
                        0.0f32,
                        255u8,
                        220u8,
                        0u8,
                        0.0f32,
                        0.0f32,
                        1.0f32,
                    )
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

// ---------------------------------------------------------------------------
// Far (HLOD) facade atlas: per-family channel data
// ---------------------------------------------------------------------------

/// Where one channel of one atlas family comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtlasChannelSource {
    /// Real data, tiled from the family's own map into its atlas cell.
    Tiled { file: &'static str },
    /// The family has no such map. The neutral texel is still bound, but the
    /// fallback is recorded by name so QA can fail on it instead of the far
    /// surface silently flattening.
    Fallback { reason: &'static str },
}

/// One family's contribution to the far atlas, in manifest (= tile) order.
#[derive(Clone, Debug)]
pub struct AtlasFamilyChannels {
    pub id: String,
    pub tile: usize,
    pub normal: AtlasChannelSource,
    pub arm: AtlasChannelSource,
}

/// Composed far-atlas channels plus the provenance of every family.
pub struct FacadeAtlasChannels {
    pub grid: u32,
    pub cell: u32,
    pub families: Vec<AtlasFamilyChannels>,
    pub normal: Option<image::RgbaImage>,
    pub arm: Option<image::RgbaImage>,
    /// Set when the directory next to the atlas has no family manifest, so the
    /// far path could not resolve any family at all.
    pub manifest_error: Option<String>,
}

impl FacadeAtlasChannels {
    /// One line per family/channel that had to fall back.
    pub fn fallbacks(&self) -> Vec<String> {
        let mut out = Vec::new();
        for family in &self.families {
            for (channel, source) in [("normal", family.normal), ("arm", family.arm)] {
                if let AtlasChannelSource::Fallback { reason } = source {
                    out.push(format!(
                        "atlas family '{}' tile {} {channel}: {reason}",
                        family.id, family.tile
                    ));
                }
            }
        }
        out
    }

    /// Everything the far path would silently flatten. Empty means the far path
    /// binds real channel data for every family, which is what QA requires.
    pub fn qa_failures(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(error) = &self.manifest_error {
            out.push(format!("far atlas has no usable family manifest: {error}"));
        }
        out.extend(self.fallbacks());
        if self.normal.is_none() {
            out.push("far atlas binds no normal channel".to_string());
        }
        if self.arm.is_none() {
            out.push("far atlas binds no roughness/metalness channel".to_string());
        }
        out
    }

    /// Families whose channel is real data rather than the declared fallback.
    pub fn tiled_family_count(&self, channel: &str) -> usize {
        self.families
            .iter()
            .filter(|family| {
                let source = if channel == "normal" {
                    family.normal
                } else {
                    family.arm
                };
                matches!(source, AtlasChannelSource::Tiled { .. })
            })
            .count()
    }
}

#[derive(serde::Deserialize)]
struct FacadeManifestFile {
    materials: Vec<FacadeManifestEntry>,
}

#[derive(serde::Deserialize)]
struct FacadeManifestEntry {
    id: String,
}

fn read_family_ids(manifest: &Path) -> Vec<String> {
    std::fs::read_to_string(manifest)
        .ok()
        .and_then(|text| serde_json::from_str::<FacadeManifestFile>(&text).ok())
        .map(|file| file.materials.into_iter().map(|entry| entry.id).collect())
        .unwrap_or_default()
}

/// Recognises a multi-family atlas directory: albedo only, next to a family
/// manifest, and not itself one of the listed families.
///
/// This is what lets the far path bind per-family channels without any change to
/// the caller that registers the atlas.
pub fn facade_atlas_manifest(dir: &Path) -> Option<std::path::PathBuf> {
    let parent = dir.parent()?;
    let manifest = parent.join("facades_manifest.json");
    if !manifest.is_file() {
        return None;
    }
    let has_own_channels = ["normal.jpg", "normal.png", "rough.jpg", "rough.png"]
        .iter()
        .any(|name| dir.join(name).is_file());
    if has_own_channels {
        return None;
    }
    let name = dir.file_name()?.to_str()?;
    let listed = read_family_ids(&manifest)
        .iter()
        .any(|id| id.as_str() == name);
    (!listed).then_some(manifest)
}

/// Composes the tiled normal and packed-ARM atlases for `atlas_dir`.
///
/// The twelve families ship normal and ARM maps, but the far path used to bind a
/// flat normal plus one fixed roughness/metalness for all of them, so distant
/// glass, brick and asphalt shaded identically. Each family's 128 px LowMip
/// companion is used where one exists (the far path is past 130 m, so a 128 px
/// cell is ample and 64 times cheaper to decode than the 1K map); the full map is
/// the second choice, resized into the cell. The result is squashed into the same
/// cell grid the albedo atlas uses, so the existing island UVs and the 3% gutter
/// keep working.
///
/// `arm_fallback` is the declared neutral `[AO, roughness, metallic, alpha]` used
/// for a family that has no packed ARM (and for the unused cells).
pub fn facade_atlas_channels(
    atlas_dir: &Path,
    grid: u32,
    arm_fallback: [u8; 4],
) -> FacadeAtlasChannels {
    let grid = grid.max(4);
    let cell = (grid / 4).max(1);
    let mut channels = FacadeAtlasChannels {
        grid,
        cell,
        families: Vec::new(),
        normal: None,
        arm: None,
        manifest_error: None,
    };
    let Some(manifest) = facade_atlas_manifest(atlas_dir) else {
        channels.manifest_error = Some(format!("{} is not a facade atlas", atlas_dir.display()));
        return channels;
    };
    let ids = read_family_ids(&manifest);
    if ids.is_empty() {
        channels.manifest_error = Some(format!("{} lists no families", manifest.display()));
        return channels;
    }
    let parent = match atlas_dir.parent() {
        Some(parent) => parent,
        None => {
            channels.manifest_error = Some("atlas directory has no parent".to_string());
            return channels;
        }
    };

    let mut normal = image::RgbaImage::from_pixel(grid, grid, image::Rgba([128, 128, 255, 255]));
    let mut arm = image::RgbaImage::from_pixel(grid, grid, image::Rgba(arm_fallback));

    for (tile, id) in ids.iter().take(16).enumerate() {
        let family_dir = parent.join(id);
        let (col, row) = ((tile % 4) as u32, (tile / 4) as u32);
        let origin = ((col * cell) as i64, (row * cell) as i64);

        let normal_source = match load_family_map(
            &family_dir,
            &[
                "normal_low.jpg",
                "normal_low.png",
                "normal.jpg",
                "normal.png",
            ],
            cell,
        ) {
            Some(map) => {
                image::imageops::replace(&mut normal, &map, origin.0, origin.1);
                AtlasChannelSource::Tiled { file: "normal.jpg" }
            }
            None => AtlasChannelSource::Fallback {
                reason: "no normal map",
            },
        };
        let arm_source = match load_family_map(
            &family_dir,
            &["rough_low.jpg", "rough_low.png", "rough.jpg", "rough.png"],
            cell,
        ) {
            Some(map) => {
                image::imageops::replace(&mut arm, &map, origin.0, origin.1);
                AtlasChannelSource::Tiled { file: "rough.jpg" }
            }
            None => AtlasChannelSource::Fallback {
                reason: "no packed ARM map",
            },
        };

        channels.families.push(AtlasFamilyChannels {
            id: id.clone(),
            tile,
            normal: normal_source,
            arm: arm_source,
        });
    }

    channels.normal = Some(normal);
    channels.arm = Some(arm);
    channels
}

/// Loads one family map and fits it to the atlas cell, squashing non-square
/// sources the same way the albedo atlas does so channels stay registered.
fn load_family_map(dir: &Path, candidates: &[&str], cell: u32) -> Option<image::RgbaImage> {
    for name in candidates {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        if let Ok(map) = image::open(&path) {
            let map = map.to_rgba8();
            if map.width() != cell || map.height() != cell {
                return Some(image::imageops::resize(
                    &map,
                    cell,
                    cell,
                    image::imageops::FilterType::Lanczos3,
                ));
            }
            return Some(map);
        }
    }
    None
}

fn load_tex_from_candidates(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    paths: &[std::path::PathBuf],
    srgb: bool,
    max_size: Option<u32>,
) -> Option<wgpu::Texture> {
    for p in paths {
        if let Ok(img) = image::open(p) {
            let mut rgba = img.to_rgba8();
            let (mut w, mut h) = rgba.dimensions();
            if let Some(limit) = max_size {
                if w > limit || h > limit {
                    rgba = image::imageops::resize(
                        &rgba,
                        w.min(limit),
                        h.min(limit),
                        image::imageops::FilterType::Triangle,
                    );
                    (w, h) = rgba.dimensions();
                }
            }
            return Some(upload_rgba(
                device,
                queue,
                &p.to_string_lossy(),
                w,
                h,
                &rgba,
                srgb,
            ));
        }
    }
    None
}

/// Validates and prepares a packed surface mask: the buffer must be exactly
/// `w * h * 4` bytes and every alpha byte is forced to 255 so presence (A >= 0.5
/// in the shader) cannot be defeated by an authoring tool that writes alpha 0.
pub fn surface_mask_rgba(w: u32, h: u32, data: &[u8]) -> Option<Vec<u8>> {
    let expected = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if w == 0 || h == 0 || data.len() != expected {
        return None;
    }
    let mut rgba = data.to_vec();
    for px in rgba.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Some(rgba)
}

/// Loads an optional `surface_mask.png`/`.jpg` next to the albedo set.
fn load_surface_mask(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    path: &Path,
    max_size: Option<u32>,
) -> Option<wgpu::Texture> {
    let mut rgba = image::open(path).ok()?.to_rgba8();
    let (mut w, mut h) = rgba.dimensions();
    if let Some(limit) = max_size {
        if w > limit || h > limit {
            rgba = image::imageops::resize(
                &rgba,
                w.min(limit),
                h.min(limit),
                image::imageops::FilterType::Triangle,
            );
            (w, h) = rgba.dimensions();
        }
    }
    let prepared = surface_mask_rgba(w, h, rgba.as_raw())?;
    Some(upload_rgba(
        device,
        queue,
        &path.to_string_lossy(),
        w,
        h,
        &prepared,
        false,
    ))
}

/// Declared neutral ARM texel for a family that ships no packed map, matching
/// the opaque fallback the single-material path already used.
fn arm_fallback_texel(rough: f32, metallic: f32) -> [u8; 4] {
    [
        255,
        (rough * 255.0).clamp(10.0, 255.0) as u8,
        (metallic * 255.0).clamp(0.0, 255.0) as u8,
        255,
    ]
}

fn solid_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    rgba: [u8; 4],
    srgb: bool,
) -> wgpu::Texture {
    upload_rgba(device, queue, label, 1, 1, &rgba, srgb)
}

/// Default edge cap for directly uploaded embedded GLB textures (characters,
/// crowd NPCs, vehicles, subway cars). Matches `streaming::HIGH_RES_SIZE` so
/// 2K/4K embedded PNGs cannot exhaust GPU memory on 16 GB machines.
pub const MAX_DIRECT_TEX_DIM: u32 = 1024;

fn direct_tex_max_dim() -> u32 {
    static MAX_DIM: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MAX_DIM.get_or_init(|| {
        std::env::var("GTCSA_MAX_TEX_DIM")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map(|v| v.clamp(128, 4096))
            .unwrap_or(MAX_DIRECT_TEX_DIM)
    })
}

fn upload_rgba_capped(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    w: u32,
    h: u32,
    data: &[u8],
    srgb: bool,
    max_dim: u32,
) -> wgpu::Texture {
    if (w > max_dim || h > max_dim) && w > 0 && h > 0 {
        let scale = max_dim as f32 / w.max(h) as f32;
        let nw = ((w as f32 * scale).round() as u32).clamp(1, max_dim);
        let nh = ((h as f32 * scale).round() as u32).clamp(1, max_dim);
        if let Some(src) = image::RgbaImage::from_raw(w, h, data.to_vec()) {
            let resized =
                image::imageops::resize(&src, nw, nh, image::imageops::FilterType::Triangle);
            return upload_rgba(device, queue, label, nw, nh, resized.as_raw(), srgb);
        }
    }
    upload_rgba(device, queue, label, w, h, data, srgb)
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
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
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
        // Generate level 1 directly from `data` to avoid cloning the full
        // base mip on the CPU.
        let mut dst_w = (src_w / 2).max(1);
        let mut dst_h = (src_h / 2).max(1);
        let mut dst = vec![0u8; (dst_w * dst_h * 4) as usize];
        downsample_wrapped(data, src_w, src_h, &mut dst, dst_w, dst_h, gamma.as_ref());
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 1,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &dst,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * dst_w),
                rows_per_image: Some(dst_h),
            },
            wgpu::Extent3d {
                width: dst_w,
                height: dst_h,
                depth_or_array_layers: 1,
            },
        );
        let mut src = dst;
        src_w = dst_w;
        src_h = dst_h;
        for level in 2..levels {
            dst_w = (src_w / 2).max(1);
            dst_h = (src_h / 2).max(1);
            let mut next = vec![0u8; (dst_w * dst_h * 4) as usize];
            downsample_wrapped(&src, src_w, src_h, &mut next, dst_w, dst_h, gamma.as_ref());
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &next,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * dst_w),
                    rows_per_image: Some(dst_h),
                },
                wgpu::Extent3d {
                    width: dst_w,
                    height: dst_h,
                    depth_or_array_layers: 1,
                },
            );
            src = next;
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
pub(crate) struct GammaTables {
    to_linear: [f32; 256],
    to_encoded: Vec<u8>,
}

impl GammaTables {
    pub(crate) fn new() -> Self {
        let mut to_linear = [0.0f32; 256];
        for (i, slot) in to_linear.iter_mut().enumerate() {
            *slot = (i as f32 / 255.0).powf(2.2);
        }
        let mut to_encoded = vec![0u8; 4096];
        for (i, slot) in to_encoded.iter_mut().enumerate() {
            let lin = i as f32 / 4095.0;
            *slot = (lin.powf(1.0 / 2.2) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
        Self {
            to_linear,
            to_encoded,
        }
    }

    #[inline]
    fn encode(&self, linear: f32) -> u8 {
        let idx = (linear.clamp(0.0, 1.0) * 4095.0 + 0.5) as usize;
        self.to_encoded[idx.min(4095)]
    }
}

/// Box-filter 2x2 downsample with wrap-around addressing, matching the Repeat sampler
/// so tileable procedural surfaces never seam at coarse mip levels.
pub(crate) fn downsample_wrapped(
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
            let p = [
                idx(sx, sy),
                idx(sx + 1, sy),
                idx(sx, sy + 1),
                idx(sx + 1, sy + 1),
            ];
            let out = ((y * dw + x) * 4) as usize;
            let a_sum: u32 = p.iter().map(|&pi| src[pi + 3] as u32).sum();
            let has_alpha_cutout = a_sum > 0 && a_sum < 1020;
            match gamma {
                Some(g) => {
                    if has_alpha_cutout {
                        let w_sum = a_sum as f32;
                        for c in 0..3 {
                            let mut acc = 0.0f32;
                            for &pi in &p {
                                let w = src[pi + 3] as f32;
                                acc += g.to_linear[src[pi + c] as usize] * w;
                            }
                            dst[out + c] = g.encode(acc / w_sum);
                        }
                    } else {
                        for c in 0..3 {
                            let mut acc = 0.0f32;
                            for &pi in &p {
                                acc += g.to_linear[src[pi + c] as usize];
                            }
                            dst[out + c] = g.encode(acc * 0.25);
                        }
                    }
                }
                None => {
                    if has_alpha_cutout {
                        for c in 0..3 {
                            let acc: u32 = p
                                .iter()
                                .map(|&pi| src[pi + c] as u32 * src[pi + 3] as u32)
                                .sum();
                            dst[out + c] = (acc / a_sum) as u8;
                        }
                    } else {
                        for c in 0..3 {
                            let acc: u32 = p.iter().map(|&pi| src[pi + c] as u32).sum();
                            dst[out + c] = (acc / 4) as u8;
                        }
                    }
                }
            }
            // Alpha stays linear (cutout masks / heights).
            dst[out + 3] = (a_sum / 4) as u8;
        }
    }
}

#[cfg(test)]
mod mask_tests {
    use super::*;

    #[test]
    fn surface_mask_forces_presence_and_rejects_bad_sizes() {
        // Neutral fallback must read as "no mask".
        assert_eq!(SURFACE_MASK_NEUTRAL[3], 0);
        assert_eq!(SURFACE_MASK_FILE, "surface_mask.png");

        let data = vec![10u8, 20, 30, 0, 40, 50, 60, 0];
        let prepared = surface_mask_rgba(2, 1, &data).expect("2x1 mask");
        assert_eq!(prepared.len(), 8);
        assert_eq!(prepared[3], 255);
        assert_eq!(prepared[7], 255);
        assert_eq!(&prepared[..3], &[10, 20, 30], "channels are untouched");
        // The input buffer is not modified in place.
        assert_eq!(data[3], 0);

        assert_eq!(surface_mask_rgba(2, 1, &data[..7]), None);
        assert_eq!(surface_mask_rgba(0, 1, &[]), None);
        assert_eq!(surface_mask_rgba(u32::MAX, u32::MAX, &data), None);
    }

    fn write_family(dir: &Path, id: &str, normal: bool, arm: bool) {
        let family = dir.join(id);
        std::fs::create_dir_all(&family).unwrap();
        image::RgbaImage::from_pixel(64, 32, image::Rgba([10, 20, 30, 255]))
            .save(family.join("albedo.png"))
            .unwrap();
        if normal {
            image::RgbaImage::from_pixel(64, 32, image::Rgba([128, 128, 255, 255]))
                .save(family.join("normal.png"))
                .unwrap();
        }
        if arm {
            image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 90, 0, 255]))
                .save(family.join("rough.png"))
                .unwrap();
        }
    }

    fn write_manifest(dir: &Path, ids: &[&str]) {
        let materials: Vec<String> = ids
            .iter()
            .map(|id| format!("{{\"id\": \"{id}\"}}"))
            .collect();
        std::fs::write(
            dir.join("facades_manifest.json"),
            format!("{{\"materials\": [{}]}}", materials.join(",")),
        )
        .unwrap();
    }

    /// v0.2.7 A2 defect 1: the far atlas bound a flat normal and one fixed
    /// roughness/metalness for every family. It must bind each family's own maps.
    #[test]
    fn far_atlas_binds_each_family_normal_and_arm() {
        let root = std::env::temp_dir().join(format!("gtcsa_atlas_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let atlas = root.join("atlas");
        std::fs::create_dir_all(&atlas).unwrap();
        write_manifest(&root, &["family_a", "family_b"]);
        write_family(&root, "family_a", true, true);
        write_family(&root, "family_b", true, true);
        image::RgbaImage::from_pixel(1024, 1024, image::Rgba([80, 80, 80, 255]))
            .save(atlas.join("albedo.png"))
            .unwrap();

        let channels = facade_atlas_channels(&atlas, 1024, arm_fallback_texel(0.62, 0.18));
        assert_eq!(channels.families.len(), 2);
        assert_eq!(channels.cell, 256);
        assert_eq!(channels.tiled_family_count("normal"), 2);
        assert_eq!(channels.tiled_family_count("arm"), 2);
        assert!(
            channels.qa_failures().is_empty(),
            "unexpected far-atlas fallbacks: {:?}",
            channels.qa_failures()
        );

        // Family B's cell must carry family B's ARM data, not the neutral texel.
        let arm = channels.arm.as_ref().unwrap();
        let pixel = arm.get_pixel(256, 0);
        assert_eq!(pixel.0, [255, 90, 0, 255], "tile 1 ARM was not tiled");
        // A cell with no family keeps the declared neutral fallback.
        let unused = arm.get_pixel(0, 256);
        assert_eq!(unused.0, arm_fallback_texel(0.62, 0.18));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The far atlas must prefer the 128 px LowMip companions: composing the 1K
    /// normal/ARM maps costs seconds of startup and 4x the texture budget for
    /// detail no viewer can resolve past 130 m.
    #[test]
    fn far_atlas_prefers_the_low_mip_companions() {
        let root = std::env::temp_dir().join(format!("gtcsa_atlas_low_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let atlas = root.join("atlas");
        std::fs::create_dir_all(&atlas).unwrap();
        write_manifest(&root, &["family_a"]);
        write_family(&root, "family_a", true, true);
        // A companion that is clearly distinguishable from the full map.
        image::RgbaImage::from_pixel(128, 128, image::Rgba([7, 200, 9, 255]))
            .save(root.join("family_a/normal_low.png"))
            .unwrap();
        image::RgbaImage::from_pixel(1024, 1024, image::Rgba([80, 80, 80, 255]))
            .save(atlas.join("albedo.png"))
            .unwrap();

        let channels = facade_atlas_channels(&atlas, 512, arm_fallback_texel(0.62, 0.18));
        assert_eq!(channels.cell, 128);
        let normal = channels.normal.as_ref().unwrap();
        assert_eq!(
            normal.get_pixel(0, 0).0,
            [7, 200, 9, 255],
            "the far atlas must use normal_low.jpg when the family ships one"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A family that genuinely cannot supply a map must be named, not flattened
    /// silently: this is the QA signal the old path never produced.
    #[test]
    fn far_atlas_names_a_family_that_cannot_supply_a_map() {
        let root = std::env::temp_dir().join(format!("gtcsa_atlas_qa_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let atlas = root.join("atlas");
        std::fs::create_dir_all(&atlas).unwrap();
        write_manifest(&root, &["complete", "no_normal"]);
        write_family(&root, "complete", true, true);
        write_family(&root, "no_normal", false, true);
        image::RgbaImage::from_pixel(1024, 1024, image::Rgba([80, 80, 80, 255]))
            .save(atlas.join("albedo.png"))
            .unwrap();

        let channels = facade_atlas_channels(&atlas, 1024, arm_fallback_texel(0.62, 0.18));
        assert_eq!(channels.tiled_family_count("normal"), 1);
        let failures = channels.qa_failures();
        assert_eq!(failures.len(), 1, "unexpected failures: {failures:?}");
        assert!(
            failures[0].contains("no_normal") && failures[0].contains("no normal map"),
            "the failure must name the family and the missing map: {}",
            failures[0]
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The shipped atlas must pass its own QA: twelve families, twelve tiled
    /// normal and ARM cells, no fallback. This is the regression that the old
    /// solid-channel far path could never pass.
    #[test]
    fn shipped_atlas_passes_channel_qa() {
        let atlas =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures/hk_facades/atlas");
        if !atlas.join("albedo.jpg").is_file() {
            eprintln!("skipping: shipped atlas not present at {}", atlas.display());
            return;
        }
        let started = std::time::Instant::now();
        let channels = facade_atlas_channels(&atlas, 512, arm_fallback_texel(0.62, 0.18));
        let compose_us = started.elapsed().as_micros();
        assert_eq!(channels.families.len(), 12);
        assert_eq!(channels.tiled_family_count("normal"), 12);
        assert_eq!(channels.tiled_family_count("arm"), 12);
        assert!(
            channels.qa_failures().is_empty(),
            "shipped far atlas would flatten: {:?}",
            channels.qa_failures()
        );
        let cell_bytes = (channels.cell * channels.cell * 4) as usize;
        eprintln!(
            "[atlas] 12 families: normal {} KiB + ARM {} KiB resident, composed in {:.1} ms",
            channels.normal.as_ref().map_or(0, |map| map.as_raw().len()) / 1024,
            channels.arm.as_ref().map_or(0, |map| map.as_raw().len()) / 1024,
            compose_us as f64 / 1000.0
        );
        assert_eq!(cell_bytes, 128 * 128 * 4);
    }

    /// A family directory is never mistaken for an atlas, even when it is next to
    /// the manifest and has lost its own maps.
    #[test]
    fn family_directory_is_not_treated_as_an_atlas() {
        let root = std::env::temp_dir().join(format!("gtcsa_not_atlas_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        write_manifest(&root, &["bare_family"]);
        write_family(&root, "bare_family", false, false);
        assert_eq!(facade_atlas_manifest(&root.join("bare_family")), None);
        assert!(facade_atlas_manifest(&root).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod ground_tests {
    use super::*;

    /// Detection must catch both POSIX and Windows separators and reject every
    /// other texture family so non-ground materials stay on the legacy path.
    #[test]
    fn ground_detection_matches_only_the_ground_root() {
        assert!(is_ground_material_dir(Path::new(
            "assets/textures/ground/granite_slabs"
        )));
        assert!(is_ground_material_dir(Path::new(
            r"C:\GTCSA\assets\textures\ground\asphalt_fine"
        )));
        assert!(is_ground_material_dir(Path::new(
            "assets/textures/ground/tactile_yellow/"
        )));
        assert!(!is_ground_material_dir(Path::new(
            "assets/textures/hk_facades/family_a"
        )));
        assert!(!is_ground_material_dir(Path::new(
            "assets/textures/groundcover/foo"
        )));
        assert!(!is_ground_material_dir(Path::new(
            "assets/textures/asphalt_fine"
        )));
    }

    /// `tile_metres` comes from the frozen Wave 0 manifest; the shader projects
    /// world XZ onto UV with it (`uv = world_xz / tile_metres`).
    #[test]
    fn ground_tile_metres_reads_the_manifest() {
        assert!((ground_tile_metres("granite_pavers_running_bond") - 2.4).abs() < 1e-6);
        assert!((ground_tile_metres("tactile_yellow") - 0.6).abs() < 1e-6);
        assert!((ground_tile_metres("concrete_pavers") - 1.6).abs() < 1e-6);
        assert!((ground_tile_metres("curb_granite") - 2.0).abs() < 1e-6);
        assert_eq!(
            ground_tile_metres("no_such_set"),
            GROUND_DEFAULT_TILE_METRES
        );
    }

    /// Neutral fallbacks must be no-op for the ground stack: macro is neutral
    /// value/hue with zero wear, seams have no joint and full height, height is
    /// full. Presence bytes are always 255 so the layout matches.
    #[test]
    fn neutral_ground_texels_are_no_ops() {
        assert_eq!(GROUND_MACRO_NEUTRAL, [128, 128, 0, 255]);
        assert_eq!(GROUND_SEAMS_NEUTRAL, [0, 128, 255, 255]);
        assert_eq!(GROUND_HEIGHT_NEUTRAL, [255, 255, 255, 255]);
        assert_eq!(SURFACE_MASK_NEUTRAL[3], 0, "mask neutral stays absent");
    }

    /// Every shipped ground set must carry the companion maps the loader binds.
    #[test]
    fn shipped_ground_sets_have_companion_maps() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures/ground");
        if !root.is_dir() {
            eprintln!(
                "skipping: ground textures not present at {}",
                root.display()
            );
            return;
        }
        let manifest: GroundManifestFile =
            serde_json::from_str(GROUND_TEXTURE_MANIFEST).expect("ground manifest parses");
        assert_eq!(manifest.sets.len(), 12);
        for set in &manifest.sets {
            let dir = root.join(&set.name);
            assert!(
                is_ground_material_dir(&dir),
                "manifest set {} must be detected as ground",
                set.name
            );
            assert!(
                (ground_tile_metres(&set.name) - set.tile_metres).abs() < 1e-6,
                "tile_metres mismatch for {}",
                set.name
            );
            for file in [
                "albedo.jpg",
                "normal.jpg",
                "rough.jpg",
                "macro.png",
                "seams.png",
                "height.png",
            ] {
                assert!(
                    dir.join(file).is_file(),
                    "ground set {} is missing {file}",
                    set.name
                );
            }
        }
    }
}

/// v0.3.1 WS-P2A: layered material + clearcoat shader contract.
///
/// These tests live in `material.rs` because the workstream owns the chunk
/// files and `pbr.wgsl` but not `context.rs`; they assemble the exact Wave 0
/// chunk order (same as `context.rs::PBR_CHUNK_ORDER`) and run naga validation
/// so a malformed hook signature fails in `cargo test -p engine_render`.
#[cfg(test)]
mod layered_material_tests {

    const CHUNKS: &[(&str, &str)] = &[
        (
            "inc/emissive.wgsl",
            include_str!("../../../assets/shaders/inc/emissive.wgsl"),
        ),
        (
            "inc/ground_detail.wgsl",
            include_str!("../../../assets/shaders/inc/ground_detail.wgsl"),
        ),
        (
            "inc/surface_layers.wgsl",
            include_str!("../../../assets/shaders/inc/surface_layers.wgsl"),
        ),
        (
            "inc/detail_maps.wgsl",
            include_str!("../../../assets/shaders/inc/detail_maps.wgsl"),
        ),
        (
            "inc/wetness.wgsl",
            include_str!("../../../assets/shaders/inc/wetness.wgsl"),
        ),
        (
            "inc/foliage.wgsl",
            include_str!("../../../assets/shaders/inc/foliage.wgsl"),
        ),
        (
            "inc/clearcoat.wgsl",
            include_str!("../../../assets/shaders/inc/clearcoat.wgsl"),
        ),
        (
            "inc/interior_parallax.wgsl",
            include_str!("../../../assets/shaders/inc/interior_parallax.wgsl"),
        ),
    ];

    fn validate_wgsl(name: &str, src: &str) {
        use wgpu::naga::front::wgsl;
        use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
        let module = wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name} WGSL parse failed:\n{}", e.emit_to_string(src)));
        let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} WGSL validation failed: {e:?}"));
    }

    fn pbr_source() -> String {
        let common = include_str!("../../../assets/shaders/common.wgsl");
        let mut full = String::from(common);
        for (name, chunk) in CHUNKS {
            full.push_str("\n// ---- chunk: ");
            full.push_str(name);
            full.push_str(" ----\n");
            full.push_str(chunk);
        }
        full.push('\n');
        full.push_str(include_str!("../../../assets/shaders/pbr.wgsl"));
        full
    }

    /// Full PBR shader (common + ordered chunks + body) must parse and validate
    /// with the new clearcoat lobes and weighted layering hooks in place.
    #[test]
    fn pbr_shader_with_chunks_validates() {
        validate_wgsl("pbr.wgsl", &pbr_source());
    }

    /// Each WS-P2A chunk must also validate standalone with only common.wgsl
    /// (the Wave 0 chunk contract), which proves neither chunk reaches for
    /// pbr.wgsl bindings or helpers it does not own.
    #[test]
    fn layered_chunks_validate_standalone_with_common() {
        let common = include_str!("../../../assets/shaders/common.wgsl");
        for name in ["inc/surface_layers.wgsl", "inc/detail_maps.wgsl"] {
            let chunk = CHUNKS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, c)| *c)
                .unwrap_or_else(|| panic!("missing chunk {name}"));
            validate_wgsl(name, &format!("{common}\n{chunk}"));
        }
    }

    /// Clearcoat must be wired into all three direct lobes plus the env hook,
    /// decoded exactly once, and never run the POM march.
    #[test]
    fn pbr_wgsl_wires_clearcoat_lobes() {
        let src = include_str!("../../../assets/shaders/pbr.wgsl");
        assert_eq!(
            src.matches("let cc_w = cc_weight(in.tint_snow);").count(),
            1,
            "clearcoat weight must be decoded exactly once"
        );
        assert!(
            src.contains("cc_specular(n, v, l_sun, cc_rough, cc_f0, cc_w) * rad"),
            "sun lobe must add cc_specular"
        );
        assert!(
            src.contains("cc_specular(n, v, l, cc_rough, cc_f0, cc_w) * rad"),
            "point-light lobe must add cc_specular"
        );
        assert!(
            src.contains("cc_specular(n, v, l, cc_rough, cc_f0, cc_w)\n                        * u_frame.spot_color.rgb"),
            "spot-light lobe must add cc_specular"
        );
        assert!(
            src.contains("cc_apply_energy(spec_env, cc_env * (1.0 - rough * 0.25), cc_w)"),
            "env hook must blend the coat lobe with cc_apply_energy"
        );
        assert!(
            src.contains("let is_clearcoat_flag = in.tint_snow.w < 0.0 && in.tint_snow.w >= -0.5;"),
            "clearcoat range must be excluded from the POM gate"
        );
        assert!(
            !src.contains("1.0 + 0.0 * cc_w"),
            "placeholder clearcoat env stub must be gone"
        );
    }

    /// Layering hooks must pass an explicit weight gate so non-ground opaque
    /// surfaces get macro/detail variation while ground, glass, emissive
    /// panels and clearcoat stay bit-exact neutral.
    #[test]
    fn pbr_wgsl_gates_layered_hooks() {
        let src = include_str!("../../../assets/shaders/pbr.wgsl");
        assert!(src.contains("sl_albedo(albedo, wp, n, sl_w)"));
        assert!(src.contains("sl_roughness(rough, wp, sl_w)"));
        assert!(src.contains("dm_albedo(albedo, surf_uv, dm_w)"));
        assert!(src.contains("dm_normal(n, surf_uv, dm_w)"));
        assert!(
            src.contains("is_ground || is_emissive_panel || is_arch_glass || rough < 0.30 || is_clearcoat_flag"),
            "gate must exclude ground, emissive panels, glass/polished metal and clearcoat"
        );
        for (name, chunk) in CHUNKS {
            if *name == "inc/surface_layers.wgsl" || *name == "inc/detail_maps.wgsl" {
                assert!(
                    chunk.contains("if (weight <= 0.0)"),
                    "{name} must early-out to its input at weight 0 for identity"
                );
            }
        }
    }

    /// Mirrors `cc_weight` from `inc/clearcoat.wgsl` and checks the reserved
    /// `[-0.5, 0)` range does not collide with any existing look flag, so
    /// uncoated materials keep `cc_w == 0.0`.
    #[test]
    fn clearcoat_weight_range_is_disjoint_from_existing_flags() {
        fn cc_weight(w: f32) -> f32 {
            if w < 0.0 && w >= -0.5 {
                (-2.0 * w).clamp(0.0, 1.0)
            } else {
                0.0
            }
        }
        // Existing flags / ordinary materials.
        for w in [0.0f32, 0.15, 0.5, 1.0, 1.5, 2.0, -0.5 - 1e-4, -1.0, -2.0] {
            assert_eq!(cc_weight(w), 0.0, "flag w={w} must not enable clearcoat");
        }
        // Clearcoat encoding: w = -0.5 * weight.
        assert_eq!(cc_weight(-0.5), 1.0);
        assert!((cc_weight(-0.25) - 0.5).abs() < 1e-6);
        assert!((cc_weight(-0.1) - 0.2).abs() < 1e-6);
    }
}
