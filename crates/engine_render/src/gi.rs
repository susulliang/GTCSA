use bytemuck::{Pod, Zeroable};
use engine_core::Aabb;
use glam::{Mat4, Vec3};

pub const PROBE_DIMS: [u32; 3] = [16, 4, 16];
pub const PROBE_CELL_SIZE: f32 = 6.0;
pub const PROBE_GRID_MIN: Vec3 = Vec3::new(-45.0, 1.0, -45.0);
pub const PROBE_COUNT: usize = (PROBE_DIMS[0] * PROBE_DIMS[1] * PROBE_DIMS[2]) as usize;

/// Standard cubemap face count (+X, -X, +Y, -Y, +Z, -Z).
pub const CUBE_FACE_COUNT: usize = 6;
/// Per-face vertical FOV of the reflection probe capture (degrees).
pub const CUBE_FOV_DEG: f32 = 90.0;
/// Near plane of the reflection probe capture camera (metres).
pub const CUBE_NEAR: f32 = 0.1;
/// Far plane of the reflection probe capture camera (metres).
pub const CUBE_FAR: f32 = 500.0;
/// Default per-face cubemap resolution for hero probes.
pub const REFLECTION_PROBE_DEFAULT_RES: u32 = 256;
/// Minimum accepted per-face cubemap resolution.
pub const REFLECTION_PROBE_MIN_RES: u32 = 16;
/// Maximum accepted per-face cubemap resolution.
pub const REFLECTION_PROBE_MAX_RES: u32 = 2048;
/// Standard-tier per-face cubemap resolution for the lazy reflection probe atlas.
pub const REFLECTION_PROBE_ATLAS_STANDARD_RES: u32 = 128;
/// Ultra-tier per-face cubemap resolution for the lazy reflection probe atlas.
pub const REFLECTION_PROBE_ATLAS_ULTRA_RES: u32 = 256;
/// Bytes per texel for RGBA8 cubemap faces.
const REFLECTION_PROBE_ATLAS_BYTES_PER_TEXEL: u64 = 4;

/// A local reflection probe: a capture point plus an axis-aligned box region
/// the captured cubemap represents. Sampled with parallax-corrected box
/// projection (`box_project_dir`).
///
/// * `center`: cubemap capture position in world metres.
/// * `radius`: selection radius around `center` (the probe claims points
///   within this distance even if they sit just outside the box).
/// * `box_min` / `box_max`: world-space AABB used for box-projected sampling.
/// * `cubemap_res`: square per-face capture resolution in texels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReflectionProbe {
    pub center: Vec3,
    pub radius: f32,
    pub box_min: Vec3,
    pub box_max: Vec3,
    pub cubemap_res: u32,
}

impl Default for ReflectionProbe {
    fn default() -> Self {
        Self {
            center: Vec3::ZERO,
            radius: 16.0,
            box_min: Vec3::splat(-16.0),
            box_max: Vec3::splat(16.0),
            cubemap_res: REFLECTION_PROBE_DEFAULT_RES,
        }
    }
}

fn finite_vec3(v: Vec3, fallback: Vec3) -> Vec3 {
    Vec3::new(
        if v.x.is_finite() { v.x } else { fallback.x },
        if v.y.is_finite() { v.y } else { fallback.y },
        if v.z.is_finite() { v.z } else { fallback.z },
    )
}

impl ReflectionProbe {
    /// Returns a copy with finite, ordered geometry: non-finite components are
    /// replaced by defaults, `box_min`/`box_max` are sorted per axis, the box
    /// is expanded to contain `center` with a small minimum half-extent,
    /// `radius` is finite and at least 1 m, and `cubemap_res` is clamped to
    /// `[REFLECTION_PROBE_MIN_RES, REFLECTION_PROBE_MAX_RES]` (0 maps to the
    /// default resolution).
    pub fn sanitized(&self) -> Self {
        let center = finite_vec3(self.center, Vec3::ZERO);
        let radius = if self.radius.is_finite() {
            self.radius.max(1.0)
        } else {
            16.0
        };
        let fallback_lo = center - Vec3::splat(radius);
        let fallback_hi = center + Vec3::splat(radius);
        let raw_lo = finite_vec3(self.box_min, fallback_lo);
        let raw_hi = finite_vec3(self.box_max, fallback_hi);
        let sorted_lo = raw_lo.min(raw_hi);
        let sorted_hi = raw_lo.max(raw_hi);
        // Keep the box non-degenerate and guaranteed to contain `center`.
        let eps = 0.01;
        let box_min = sorted_lo.min(center - Vec3::splat(eps));
        let box_max = sorted_hi.max(center + Vec3::splat(eps));
        let cubemap_res = if self.cubemap_res == 0 {
            REFLECTION_PROBE_DEFAULT_RES
        } else {
            self.cubemap_res
                .clamp(REFLECTION_PROBE_MIN_RES, REFLECTION_PROBE_MAX_RES)
        };
        Self {
            center,
            radius,
            box_min,
            box_max,
            cubemap_res,
        }
    }

    /// Whether `pos` lies inside the probe's box (inclusive bounds).
    pub fn box_contains(&self, pos: Vec3) -> bool {
        let p = self.sanitized();
        pos.x >= p.box_min.x
            && pos.x <= p.box_max.x
            && pos.y >= p.box_min.y
            && pos.y <= p.box_max.y
            && pos.z >= p.box_min.z
            && pos.z <= p.box_max.z
    }
}

/// Deterministic look-dev reflection probe anchors for the Chongqing CBD hero
/// zones.
///
/// Coordinates are slice-frame world metres (river datum, +Z south), copied
/// from the `geography_cq` landmark constants so `engine_render` does not need
/// to depend on the game crate:
/// * monument plaza: `MONUMENT_X/Z` = 352.8 / 696.7, deck `PLAZA_DECK_Y` = 81
/// * GUCCI street/forecourt: podium centre 412 / 688, forecourt toward plaza
/// * Apple Store cylinder: `APPLE_X/Z` = 320 / 668, platform y ~ 81.9
/// * Hongyadong corridor: Cangbai Rd / 11F gate 544.8 / 190.5, road y ~ 60
/// * Raffles City: podium origin 1276 / -196, forecourt terrace y = 36
///
/// These are look-dev anchors, not gameplay-critical data: re-anchor or
/// re-capture if landmarks move.
pub fn hero_reflection_probes() -> Vec<ReflectionProbe> {
    vec![
        // Jiefangbei monument plaza (106 m x 102 m square around the monument).
        ReflectionProbe {
            center: Vec3::new(352.8, 85.0, 696.7),
            radius: 48.0,
            box_min: Vec3::new(300.0, 81.0, 646.0),
            box_max: Vec3::new(406.0, 150.0, 748.0),
            cubemap_res: REFLECTION_PROBE_DEFAULT_RES,
        },
        // GUCCI / Golden Eagle forecourt between the podium and the plaza.
        ReflectionProbe {
            center: Vec3::new(404.0, 85.0, 690.0),
            radius: 30.0,
            box_min: Vec3::new(378.0, 81.0, 662.0),
            box_max: Vec3::new(432.0, 140.0, 716.0),
            cubemap_res: REFLECTION_PROBE_DEFAULT_RES,
        },
        // Apple Store glass cylinder and stepped platform.
        ReflectionProbe {
            center: Vec3::new(320.0, 86.0, 668.0),
            radius: 20.0,
            box_min: Vec3::new(304.0, 81.9, 652.0),
            box_max: Vec3::new(336.0, 112.0, 684.0),
            cubemap_res: REFLECTION_PROBE_DEFAULT_RES,
        },
        // Hongyadong pedestrian corridor (Cangbai Rd -> Hongyadong 11F gate).
        ReflectionProbe {
            center: Vec3::new(544.8, 64.0, 190.5),
            radius: 36.0,
            box_min: Vec3::new(514.0, 54.0, 160.0),
            box_max: Vec3::new(576.0, 100.0, 222.0),
            cubemap_res: REFLECTION_PROBE_DEFAULT_RES,
        },
        // Raffles City retail podium forecourt / granite apron.
        ReflectionProbe {
            center: Vec3::new(1276.0, 42.0, -196.0),
            radius: 60.0,
            box_min: Vec3::new(1216.0, 36.0, -256.0),
            box_max: Vec3::new(1336.0, 110.0, -136.0),
            cubemap_res: REFLECTION_PROBE_DEFAULT_RES,
        },
    ]
}

/// The six standard cubemap face view matrices for a capture at `center`, in
/// face order `+X, -X, +Y, -Y, +Z, -Z` (matching wgpu/GL cubemap layer order).
/// Right-handed view matrices (`-Z` looks along each face direction) with the
/// conventional per-face up vectors.
pub fn cube_face_views(center: Vec3) -> [Mat4; CUBE_FACE_COUNT] {
    let faces: [(Vec3, Vec3); CUBE_FACE_COUNT] = [
        (Vec3::X, Vec3::NEG_Y),
        (Vec3::NEG_X, Vec3::NEG_Y),
        (Vec3::Y, Vec3::Z),
        (Vec3::NEG_Y, Vec3::NEG_Z),
        (Vec3::Z, Vec3::NEG_Y),
        (Vec3::NEG_Z, Vec3::NEG_Y),
    ];
    faces.map(|(dir, up)| glam::camera::rh::view::look_at_mat4(center, center + dir, up))
}

/// 90-degree, square (aspect 1) perspective projection for probe capture,
/// with near = `CUBE_NEAR` (0.1 m) and far = `CUBE_FAR` (500 m), depth in
/// `[0, 1]` (wgpu convention).
pub fn cube_projection() -> Mat4 {
    glam::camera::rh::proj::directx::perspective(
        CUBE_FOV_DEG.to_radians(),
        1.0,
        CUBE_NEAR,
        CUBE_FAR,
    )
}

/// Selects the nearest probe that contains `pos` in its box or is within its
/// `radius`; ties keep the earlier probe. See [`DynamicGiSystem::select_probe`].
pub fn select_reflection_probe(probes: &[ReflectionProbe], pos: Vec3) -> Option<&ReflectionProbe> {
    let mut best: Option<(&ReflectionProbe, f32)> = None;
    for probe in probes {
        let inside = probe.box_contains(pos);
        let dist = probe.center.distance(pos);
        if !inside && dist > probe.radius {
            continue;
        }
        let better = match best {
            None => true,
            Some((_, best_d)) => dist < best_d,
        };
        if better {
            best = Some((probe, dist));
        }
    }
    best.map(|(probe, _)| probe)
}

/// Parallax-corrected box-projected sampling direction for `probe`.
///
/// Casts a ray from `world_pos` along `dir` (normalized internally) to the
/// far side of the probe box, then returns the unit direction from
/// `probe.center` to that hit point. Points outside the box are clamped onto
/// it first so the result is always finite, unit length, and continuous for
/// small changes in direction/position. Zero-length `dir` falls back to `+Y`.
pub fn box_project_dir(probe: &ReflectionProbe, world_pos: Vec3, dir: Vec3) -> Vec3 {
    let p = probe.sanitized();
    let d = if dir.length_squared() > 1e-12 {
        dir.normalize()
    } else {
        Vec3::Y
    };
    let origin = world_pos.clamp(p.box_min, p.box_max);
    // Exit distance from the box along each axis; +inf for parallel axes.
    let exit_t = |o: f32, d: f32, lo: f32, hi: f32| -> f32 {
        if d > 1e-6 {
            (hi - o) / d
        } else if d < -1e-6 {
            (lo - o) / d
        } else {
            f32::INFINITY
        }
    };
    let tx = exit_t(origin.x, d.x, p.box_min.x, p.box_max.x);
    let ty = exit_t(origin.y, d.y, p.box_min.y, p.box_max.y);
    let tz = exit_t(origin.z, d.z, p.box_min.z, p.box_max.z);
    let t_hit = tx.min(ty).min(tz).max(0.0);
    let hit = if t_hit.is_finite() {
        (origin + d * t_hit).clamp(p.box_min, p.box_max)
    } else {
        origin
    };
    let v = hit - p.center;
    if v.length_squared() > 1e-10 {
        v.normalize()
    } else {
        d
    }
}

/// Lazy-allocated RGBA8 cubemap array backing the local reflection probes
/// (e.g. the 5 hero anchors from [`hero_reflection_probes`]).
///
/// No GPU memory is allocated until [`Self::allocate_on_demand`] is called, and
/// [`Self::release`] drops both the texture and its `CubeArray` view cleanly.
/// Standard tier uses `128²` faces (~1.97 MB for 5 probes); Ultra tier uses
/// `256²` faces (~7.86 MB for 5 probes).
pub struct ReflectionProbeAtlas {
    face_size: u32,
    layer_count: u32,
    texture: Option<wgpu::Texture>,
    view: Option<wgpu::TextureView>,
}

impl ReflectionProbeAtlas {
    /// Creates an unallocated atlas descriptor for `layer_count` cubemaps at
    /// `face_size` texels per face (0 maps to [`REFLECTION_PROBE_ATLAS_STANDARD_RES`],
    /// otherwise clamped to `[REFLECTION_PROBE_MIN_RES, REFLECTION_PROBE_MAX_RES]`).
    pub fn new(face_size: u32, layer_count: u32) -> Self {
        let clamped_face = if face_size == 0 {
            REFLECTION_PROBE_ATLAS_STANDARD_RES
        } else {
            face_size.clamp(REFLECTION_PROBE_MIN_RES, REFLECTION_PROBE_MAX_RES)
        };
        Self {
            face_size: clamped_face,
            layer_count,
            texture: None,
            view: None,
        }
    }

    /// Creates an unallocated atlas sized for [`hero_reflection_probes`]
    /// (`128²` Standard when `ultra == false`, `256²` Ultra when `ultra == true`).
    pub fn for_hero_probes(ultra: bool) -> Self {
        let face_size = if ultra {
            REFLECTION_PROBE_ATLAS_ULTRA_RES
        } else {
            REFLECTION_PROBE_ATLAS_STANDARD_RES
        };
        Self::new(face_size, hero_reflection_probes().len() as u32)
    }

    /// Estimated RGBA8 VRAM usage in bytes for a cubemap array of `layers`
    /// probes with `face_size × face_size` faces (6 faces × 4 bytes/texel).
    pub fn estimated_vram_bytes(face_size: u32, layers: u32) -> u64 {
        let f = face_size as u64;
        f.saturating_mul(f)
            .saturating_mul(REFLECTION_PROBE_ATLAS_BYTES_PER_TEXEL)
            .saturating_mul(CUBE_FACE_COUNT as u64)
            .saturating_mul(layers as u64)
    }

    /// Allocates the backing RGBA8 cubemap array on first use. Calling this
    /// when already allocated or when `layer_count == 0` is a no-op.
    pub fn allocate_on_demand(&mut self, device: &wgpu::Device) {
        if self.texture.is_some() || self.layer_count == 0 {
            return;
        }
        let array_layers = (CUBE_FACE_COUNT as u32).saturating_mul(self.layer_count);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reflection_probe_atlas"),
            size: wgpu::Extent3d {
                width: self.face_size,
                height: self.face_size,
                depth_or_array_layers: array_layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("reflection_probe_atlas_view"),
            dimension: Some(wgpu::TextureViewDimension::CubeArray),
            array_layer_count: Some(array_layers),
            ..Default::default()
        });
        self.texture = Some(texture);
        self.view = Some(view);
    }

    /// Releases the GPU texture and view, returning the atlas to its lazy
    /// unallocated state.
    pub fn release(&mut self) {
        self.view = None;
        self.texture = None;
    }

    /// Whether the backing cubemap array texture is currently allocated.
    pub fn is_allocated(&self) -> bool {
        self.texture.is_some()
    }

    /// Per-face square resolution in texels.
    pub fn face_size(&self) -> u32 {
        self.face_size
    }

    /// Number of cubemap probe layers managed by this atlas.
    pub fn layer_count(&self) -> u32 {
        self.layer_count
    }

    /// The allocated `CubeArray` texture view, if allocated.
    pub fn view(&self) -> Option<&wgpu::TextureView> {
        self.view.as_ref()
    }

    /// The allocated backing texture, if allocated.
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.texture.as_ref()
    }

    /// Bytes currently held on the GPU (`0` while unallocated).
    pub fn allocated_vram_bytes(&self) -> u64 {
        if self.is_allocated() {
            Self::estimated_vram_bytes(self.face_size, self.layer_count)
        } else {
            0
        }
    }
}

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

/// World-space bounds of the dynamic L1 SH irradiance probe grid.
///
/// The original origin-centered map keeps `PROBE_GRID_MIN` + `PROBE_CELL_SIZE`;
/// large offset maps like Chongqing CBD call [`DynamicGiSystem::set_volume`] so
/// the hero plaza, arcades, and underground levels sit inside live probes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProbeVolume {
    pub origin: Vec3,
    pub cell_size: f32,
}

impl Default for ProbeVolume {
    fn default() -> Self {
        Self {
            origin: PROBE_GRID_MIN,
            cell_size: PROBE_CELL_SIZE,
        }
    }
}

impl ProbeVolume {
    pub fn max_bound(self) -> Vec3 {
        self.origin
            + Vec3::new(
                (PROBE_DIMS[0] - 1) as f32,
                (PROBE_DIMS[1] - 1) as f32,
                (PROBE_DIMS[2] - 1) as f32,
            ) * self.cell_size
    }

    pub fn contains(self, p: Vec3) -> bool {
        let max = self.max_bound();
        p.x >= self.origin.x
            && p.x <= max.x
            && p.y >= self.origin.y
            && p.y <= max.y
            && p.z >= self.origin.z
            && p.z <= max.z
    }

    pub fn world_pos(self, x: u32, y: u32, z: u32) -> Vec3 {
        self.origin + Vec3::new(x as f32, y as f32, z as f32) * self.cell_size
    }
}

/// Covered interior zones that get a tighter dedicated L1 SH probe volume so
/// indoor indirect light stays readable instead of collapsing into the
/// outdoor grid's occluded cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InteriorZone {
    Mall,
    AppleStore,
    ArtMuseum,
    Subway,
}

impl InteriorZone {
    /// Stable iteration order (matches [`interior_probe_volumes`]).
    pub const ALL: [InteriorZone; 4] = [
        InteriorZone::Mall,
        InteriorZone::AppleStore,
        InteriorZone::ArtMuseum,
        InteriorZone::Subway,
    ];

    pub fn label(self) -> &'static str {
        match self {
            InteriorZone::Mall => "mall",
            InteriorZone::AppleStore => "apple_store",
            InteriorZone::ArtMuseum => "art_museum",
            InteriorZone::Subway => "subway",
        }
    }
}

/// One interior probe volume anchored to a covered landmark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InteriorProbeVolume {
    pub zone: InteriorZone,
    pub volume: ProbeVolume,
}

/// Look-dev interior probe volumes (slice-frame world metres, +Z south).
///
/// Coordinates mirror the `geography_cq` / `subway_line1` landmark anchors so
/// `engine_render` does not depend on the game crate:
/// * mall: Times Square ground-floor lobby (`center` ~324,645, room y 81..87)
/// * Apple Store: glass cylinder at 320/668, platform y ~81.9, mezzanine ~88.7
/// * art museum: red-cube lobby at 307/539.4, floor ~y0+2.2
/// * subway: Jiefangbei Line 1 island platform (64 m x 15 m, platform y ~61)
const INTERIOR_PROBE_VOLUMES: [InteriorProbeVolume; 4] = [
    InteriorProbeVolume {
        zone: InteriorZone::Mall,
        volume: ProbeVolume {
            origin: Vec3::new(322.0, 80.0, 626.0),
            cell_size: 2.25,
        },
    },
    InteriorProbeVolume {
        zone: InteriorZone::AppleStore,
        volume: ProbeVolume {
            origin: Vec3::new(310.0, 81.0, 658.0),
            cell_size: 1.5,
        },
    },
    InteriorProbeVolume {
        zone: InteriorZone::ArtMuseum,
        volume: ProbeVolume {
            origin: Vec3::new(288.0, 80.0, 526.0),
            cell_size: 2.0,
        },
    },
    InteriorProbeVolume {
        zone: InteriorZone::Subway,
        volume: ProbeVolume {
            origin: Vec3::new(400.0, 56.0, 658.0),
            cell_size: 4.25,
        },
    },
];

/// The interior probe volumes, one per covered zone.
pub fn interior_probe_volumes() -> Vec<InteriorProbeVolume> {
    INTERIOR_PROBE_VOLUMES.to_vec()
}

/// Returns the interior zone whose probe volume contains `pos`, or `None` when
/// `pos` is outdoors / outside every covered interior.
pub fn interior_probe_zone_at(pos: Vec3) -> Option<InteriorZone> {
    INTERIOR_PROBE_VOLUMES
        .iter()
        .find(|v| v.volume.contains(pos))
        .map(|v| v.zone)
}

/// Look-dev volume for one interior zone (`None` for an unknown zone is
/// impossible; every [`InteriorZone::ALL`] entry has a volume).
pub fn interior_probe_volume(zone: InteriorZone) -> ProbeVolume {
    INTERIOR_PROBE_VOLUMES
        .iter()
        .find(|v| v.zone == zone)
        .map(|v| v.volume)
        .unwrap_or_default()
}

/// Ambient ceiling-bounce floor (linear RGB radiance) added to probes inside a
/// covered interior zone. Deliberately subtle so outdoor probes and the sunset
/// key are unaffected while indoor shadows keep readable contrast.
pub fn interior_zone_ambient(zone: InteriorZone) -> Vec3 {
    match zone {
        InteriorZone::Mall => Vec3::new(0.15, 0.125, 0.095),
        InteriorZone::AppleStore => Vec3::new(0.20, 0.215, 0.235),
        InteriorZone::ArtMuseum => Vec3::new(0.14, 0.115, 0.10),
        InteriorZone::Subway => Vec3::new(0.11, 0.14, 0.17),
    }
}

/// CPU-amortized + GPU-evaluated 3D dynamic irradiance probe grid (L1 Spherical Harmonics).
pub struct DynamicGiSystem {
    pub volume: ProbeVolume,
    pub probes: Vec<ProbeSh>,
    pub dirty: Vec<bool>,
    pub probe_buf: wgpu::Buffer,
    pub lights_buf: wgpu::Buffer,
    cursor: usize,
    reflection_probes: Vec<ReflectionProbe>,
    active_interior: Option<InteriorZone>,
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
            volume: ProbeVolume::default(),
            probes,
            dirty,
            probe_buf,
            lights_buf,
            cursor: 0,
            reflection_probes: Vec::new(),
            active_interior: None,
        }
    }

    /// Installs the local reflection probe set used for cubemap capture and
    /// per-pixel probe selection. Each probe is passed through
    /// [`ReflectionProbe::sanitized`]. Does not affect the L1 SH irradiance
    /// grid, so GI behaviour is unchanged when this is never called.
    pub fn set_reflection_probes(&mut self, probes: Vec<ReflectionProbe>) {
        self.reflection_probes = probes.iter().map(|p| p.sanitized()).collect();
    }

    /// The currently installed (sanitized) reflection probes.
    pub fn reflection_probes(&self) -> &[ReflectionProbe] {
        &self.reflection_probes
    }

    /// Selects the nearest reflection probe that contains `pos` in its box or
    /// is within its `radius`. Returns `None` when no probe claims `pos` (the
    /// renderer should then fall back to the skyline / `StreetEnvCard` env).
    /// Ties keep the earlier probe in the list for deterministic selection.
    pub fn select_probe(&self, pos: Vec3) -> Option<&ReflectionProbe> {
        select_reflection_probe(&self.reflection_probes, pos)
    }

    /// The interior zone whose dedicated probe volume is currently installed,
    /// or `None` when the grid covers the outdoor slice volume.
    pub fn active_interior_zone(&self) -> Option<InteriorZone> {
        self.active_interior
    }

    /// Selects the probe volume for the zone containing `pos` (allocation-free;
    /// safe to call every frame). When `pos` enters a covered interior the grid
    /// is re-anchored onto that zone's tighter volume via [`Self::set_volume`]
    /// (which marks every probe dirty). Returns the active zone, or `None` when
    /// `pos` is outside every covered interior (the caller decides whether to
    /// restore the outdoor volume with [`Self::set_volume`]).
    pub fn select_interior_volume(&mut self, pos: Vec3) -> Option<InteriorZone> {
        let zone = interior_probe_zone_at(pos);
        match zone {
            Some(z) => {
                if self.active_interior != Some(z) {
                    let v = interior_probe_volume(z);
                    self.set_volume(v.origin, v.cell_size);
                    self.active_interior = Some(z);
                }
                Some(z)
            }
            None => {
                self.active_interior = None;
                None
            }
        }
    }

    /// Re-anchors the probe volume around the active map's hero route and marks
    /// every probe dirty so the new region refreshes cleanly.
    pub fn set_volume(&mut self, origin: Vec3, cell_size: f32) {
        let cell_size = cell_size.max(1.0);
        if self.volume.origin == origin && (self.volume.cell_size - cell_size).abs() < 1e-4 {
            return;
        }
        self.volume = ProbeVolume { origin, cell_size };
        self.dirty.fill(true);
        self.cursor = 0;
    }

    pub fn invalidate_sphere(&mut self, center: Vec3, radius: f32) {
        let r2 = (radius + self.volume.cell_size).powi(2);
        for z in 0..PROBE_DIMS[2] {
            for y in 0..PROBE_DIMS[1] {
                for x in 0..PROBE_DIMS[0] {
                    let p = self.volume.world_pos(x, y, z);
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
                self.recompute_probe(
                    idx,
                    sun_dir,
                    sun_color,
                    sun_int,
                    sky_zenith,
                    sky_horizon,
                    occluders,
                    lights,
                );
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
            self.recompute_probe(
                idx,
                sun_dir,
                sun_color,
                sun_int,
                sky_zenith,
                sky_horizon,
                occluders,
                lights,
            );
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
        let p = self.volume.world_pos(x, y, z);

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

        let interior_ambient = self
            .active_interior
            .map(interior_zone_ambient)
            .unwrap_or(Vec3::ZERO);
        let light_bounce_gain = if self.active_interior.is_some() {
            0.34
        } else {
            0.18
        };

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
                let snow_bounce =
                    Vec3::new(0.62, 0.68, 0.78) * (sun_int * 0.22 * sun_vis + 0.18 * sky_vis);
                let indoor_bounce = Vec3::new(0.18, 0.16, 0.14);
                indoor_bounce.lerp(snow_bounce, sky_vis)
            } else {
                let side_sky = sky_horizon * (0.45 * sky_vis);
                let sun_bounce =
                    sun_color * (sun_int * 0.18 * sun_vis * (d.dot(sun_dir).max(0.0) * 0.5 + 0.5));
                side_sky + sun_bounce
            };

            if hit {
                rad *= 0.45;
            }
            // Covered-interior ceiling bounce floor keeps indoor probes readable.
            rad += interior_ambient;

            // Local lights indirect contribution
            for lt in lights.iter().take(16) {
                let lpos = Vec3::from_slice(&lt.pos_radius[..3]);
                let rad_l = lt.pos_radius[3];
                let to_l = lpos - p;
                let dist = to_l.length();
                if dist < rad_l * 1.35 && dist > 0.1 {
                    let ldir = to_l / dist;
                    let w =
                        (1.0 - dist / (rad_l * 1.35)).powi(2) * (d.dot(ldir).max(0.0) * 0.7 + 0.3);
                    if !is_ray_occluded(p, ldir, dist - 0.2, occluders) {
                        let col = Vec3::from_slice(&lt.color_int[..3]) * lt.color_int[3];
                        rad += col * (w * light_bounce_gain);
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
            c0: c0
                .clamp(Vec3::ZERO, Vec3::splat(1.25))
                .extend(1.0)
                .to_array(),
            cx: cx
                .clamp(Vec3::splat(-0.85), Vec3::splat(0.85))
                .extend(0.0)
                .to_array(),
            cy: cy
                .clamp(Vec3::splat(-0.85), Vec3::splat(0.85))
                .extend(0.0)
                .to_array(),
            cz: cz
                .clamp(Vec3::splat(-0.85), Vec3::splat(0.85))
                .extend(0.0)
                .to_array(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_volume_covers_origin_and_cq_volume_covers_jiefangbei() {
        let def = ProbeVolume::default();
        assert!(def.contains(Vec3::new(0.0, 5.0, 0.0)));
        assert!(!def.contains(Vec3::new(352.8, 81.0, 696.7)));

        let cq = ProbeVolume {
            origin: Vec3::new(292.0, 74.0, 650.0),
            cell_size: 7.5,
        };
        assert!(cq.contains(Vec3::new(352.8, 81.0, 696.7))); // Monument
        assert!(cq.contains(Vec3::new(320.0, 81.9, 668.0))); // Apple Store
        assert!(cq.contains(Vec3::new(341.0, 81.0, 667.0))); // GuoTai Mall
        assert!(cq.contains(Vec3::new(368.0, 84.0, 758.0))); // SE Mall
    }

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn assert_unit(v: Vec3, ctx: &str) {
        assert!(v.is_finite(), "{ctx}: non-finite {v:?}");
        assert!(
            approx(v.length(), 1.0),
            "{ctx}: not unit length ({}): {v:?}",
            v.length()
        );
    }

    #[test]
    fn reflection_probe_sanitized_orders_and_fills_geometry() {
        let bad = ReflectionProbe {
            center: Vec3::new(f32::NAN, 2.0, f32::INFINITY),
            radius: -3.0,
            box_min: Vec3::new(10.0, 10.0, 10.0),
            box_max: Vec3::new(-10.0, -10.0, -10.0),
            cubemap_res: 0,
        };
        let s = bad.sanitized();
        assert!(s.center.is_finite());
        assert_eq!(s.center, Vec3::new(0.0, 2.0, 0.0));
        assert!(s.radius >= 1.0);
        assert!(s.box_min.x < s.box_max.x);
        assert!(s.box_min.y < s.box_max.y);
        assert!(s.box_min.z < s.box_max.z);
        assert!(s.box_contains(s.center));
        assert_eq!(s.cubemap_res, REFLECTION_PROBE_DEFAULT_RES);

        let tiny = ReflectionProbe {
            center: Vec3::new(5.0, 5.0, 5.0),
            radius: 10.0,
            box_min: Vec3::splat(0.0),
            box_max: Vec3::splat(0.0),
            cubemap_res: 99_999,
        }
        .sanitized();
        assert!(tiny.box_contains(tiny.center));
        assert!(tiny.box_min.x < tiny.box_max.x);
        assert_eq!(tiny.cubemap_res, REFLECTION_PROBE_MAX_RES);
    }

    #[test]
    fn hero_probes_are_valid_and_disjoint_per_anchor() {
        let probes = hero_reflection_probes();
        assert_eq!(probes.len(), 5);
        for p in &probes {
            let s = p.sanitized();
            assert_eq!(s, *p, "hero probe must already be sanitized");
            assert!(s.box_contains(s.center));
            assert!(s.cubemap_res >= REFLECTION_PROBE_MIN_RES);
        }
        // Each hero anchor selects its own probe at the capture center.
        let anchors = [
            Vec3::new(352.8, 85.0, 696.7),   // monument plaza
            Vec3::new(404.0, 85.0, 690.0),   // GUCCI forecourt
            Vec3::new(320.0, 86.0, 668.0),   // Apple Store
            Vec3::new(544.8, 64.0, 190.5),   // Hongyadong corridor
            Vec3::new(1276.0, 42.0, -196.0), // Raffles City
        ];
        for (i, a) in anchors.iter().enumerate() {
            let picked = select_reflection_probe(&probes, *a).expect("probe selected");
            assert_eq!(picked.center, probes[i].center);
        }
    }

    #[test]
    fn select_probe_prefers_nearest_claiming_probe() {
        let probes = vec![
            ReflectionProbe {
                center: Vec3::new(0.0, 0.0, 0.0),
                radius: 20.0,
                box_min: Vec3::splat(-10.0),
                box_max: Vec3::splat(10.0),
                cubemap_res: 64,
            },
            ReflectionProbe {
                center: Vec3::new(15.0, 0.0, 0.0),
                radius: 20.0,
                box_min: Vec3::new(10.0, -10.0, -10.0),
                box_max: Vec3::new(25.0, 10.0, 10.0),
                cubemap_res: 64,
            },
        ];
        // Inside both radii: nearest center wins.
        assert_eq!(
            select_reflection_probe(&probes, Vec3::new(2.0, 0.0, 0.0))
                .unwrap()
                .center,
            Vec3::ZERO
        );
        assert_eq!(
            select_reflection_probe(&probes, Vec3::new(13.0, 0.0, 0.0))
                .unwrap()
                .center,
            Vec3::new(15.0, 0.0, 0.0)
        );
        // Outside every box and radius -> None.
        assert!(select_reflection_probe(&probes, Vec3::new(100.0, 0.0, 0.0)).is_none());
        // Empty set -> None.
        assert!(select_reflection_probe(&[], Vec3::ZERO).is_none());
        // Within radius but outside box still claims the point.
        let far = Vec3::new(0.0, 0.0, 15.0); // outside box (z>10), dist 15 < radius 20
        assert_eq!(
            select_reflection_probe(&probes, far).unwrap().center,
            Vec3::ZERO
        );
    }

    #[test]
    fn cube_face_views_are_orthonormal_and_look_along_faces() {
        let center = Vec3::new(3.0, -4.0, 5.0);
        let views = cube_face_views(center);
        let dirs = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ];
        for (i, view) in views.iter().enumerate() {
            assert!(view.is_finite(), "face {i} non-finite");
            let r = view.to_cols_array_2d();
            let cols = [
                Vec3::new(r[0][0], r[0][1], r[0][2]),
                Vec3::new(r[1][0], r[1][1], r[1][2]),
                Vec3::new(r[2][0], r[2][1], r[2][2]),
            ];
            for c in cols {
                assert_unit(c, "rotation column");
            }
            assert!(approx(cols[0].dot(cols[1]), 0.0));
            assert!(approx(cols[0].dot(cols[2]), 0.0));
            assert!(approx(cols[1].dot(cols[2]), 0.0));
            assert!(approx(cols[0].cross(cols[1]).dot(cols[2]), 1.0));
            // Camera position maps to the view-space origin.
            let origin = view.transform_point3(center);
            assert!(origin.length() < 1e-3, "face {i} center -> {origin:?}");
            // The face direction maps to view-space -Z (look direction).
            let fwd = view.transform_vector3(dirs[i]);
            assert!(
                (fwd - Vec3::NEG_Z).length() < 1e-4,
                "face {i} dir -> {fwd:?}"
            );
        }
    }

    #[test]
    fn cube_projection_is_90_degree_wgpu_depth() {
        let p = cube_projection();
        assert!(p.is_finite());
        // Near plane -> depth 0, far plane -> depth 1 (wgpu 0..1 clip depth).
        let near = p.project_point3(Vec3::new(0.0, 0.0, -CUBE_NEAR));
        let far = p.project_point3(Vec3::new(0.0, 0.0, -CUBE_FAR));
        assert!(approx(near.z, 0.0), "near z = {}", near.z);
        assert!(approx(far.z, 1.0), "far z = {}", far.z);
        // 90-degree FOV: a 45-degree off-axis ray lands on the face edge.
        let edge = p.project_point3(Vec3::new(1.0, 0.0, -1.0));
        assert!(approx(edge.x, 1.0), "edge x = {}", edge.x);
        let edge_y = p.project_point3(Vec3::new(0.0, 1.0, -1.0));
        assert!(approx(edge_y.y, 1.0), "edge y = {}", edge_y.y);
    }

    #[test]
    fn box_project_dir_is_unit_finite_and_shows_parallax() {
        let probe = ReflectionProbe {
            center: Vec3::ZERO,
            radius: 20.0,
            box_min: Vec3::splat(-10.0),
            box_max: Vec3::splat(10.0),
            cubemap_res: 64,
        };
        // Centered ray along +Z hits the +Z face at (0,0,10) -> +Z.
        let d = box_project_dir(&probe, Vec3::ZERO, Vec3::Z);
        assert_unit(d, "center +Z");
        assert!((d - Vec3::Z).length() < 1e-4);
        // Off-center origin shifts the hit point on the same face (parallax).
        let shifted = box_project_dir(&probe, Vec3::new(4.0, 0.0, 0.0), Vec3::Z);
        assert_unit(shifted, "parallax +Z");
        assert!(shifted.x > 0.2, "expected parallax tilt, got {shifted:?}");
        assert!((shifted - Vec3::new(4.0, 0.0, 10.0).normalize()).length() < 1e-4);
        // Zero direction falls back to a finite unit vector (+Y).
        let zero = box_project_dir(&probe, Vec3::ZERO, Vec3::ZERO);
        assert_unit(zero, "zero dir");
        // Points outside the box still yield unit, finite directions.
        for dir in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::new(1.0, 2.0, -3.0),
        ] {
            let out = box_project_dir(&probe, Vec3::new(50.0, -40.0, 30.0), dir);
            assert_unit(out, "outside box");
        }
    }

    #[test]
    fn interior_probe_volumes_cover_each_zone_anchor() {
        let vols = interior_probe_volumes();
        assert_eq!(vols.len(), InteriorZone::ALL.len());
        for (i, zone) in InteriorZone::ALL.iter().enumerate() {
            assert_eq!(vols[i].zone, *zone);
            assert_eq!(vols[i].volume, interior_probe_volume(*zone));
            let v = vols[i].volume;
            assert!(v.origin.is_finite() && v.cell_size.is_finite());
            assert!(v.cell_size >= 1.0 && v.cell_size <= 8.0);
            let max = v.max_bound();
            assert!(max.x > v.origin.x && max.y > v.origin.y && max.z > v.origin.z);
            assert!(!zone.label().is_empty());
        }
        // Documented landmark anchors land inside their own zone's volume.
        let anchors = [
            (InteriorZone::Mall, Vec3::new(341.6, 83.0, 645.1)),
            (InteriorZone::AppleStore, Vec3::new(320.0, 84.0, 668.0)),
            (InteriorZone::ArtMuseum, Vec3::new(295.9, 83.0, 537.2)),
            (InteriorZone::Subway, Vec3::new(434.8, 62.0, 689.2)),
        ];
        for (zone, pos) in anchors {
            assert_eq!(interior_probe_zone_at(pos), Some(zone), "{pos:?}");
        }
        // The Jiefangbei monument plaza stays outdoors.
        assert_eq!(interior_probe_zone_at(Vec3::new(352.8, 85.0, 696.7)), None);
    }

    #[test]
    fn interior_zone_ambient_is_finite_and_subtle() {
        for zone in InteriorZone::ALL {
            let a = interior_zone_ambient(zone);
            assert!(a.is_finite(), "{zone:?} ambient non-finite");
            assert!(a.min_element() > 0.0, "{zone:?} ambient too dark: {a:?}");
            assert!(
                a.max_element() < 0.30,
                "{zone:?} ambient would wash out contrast: {a:?}"
            );
        }
    }

    #[test]
    fn box_project_dir_is_continuous() {
        let probe = ReflectionProbe {
            center: Vec3::new(2.0, 1.0, -3.0),
            radius: 20.0,
            box_min: Vec3::new(-8.0, -4.0, -13.0),
            box_max: Vec3::new(12.0, 6.0, 7.0),
            cubemap_res: 64,
        };
        let origin = Vec3::new(1.0, 1.5, -2.0);
        let base_dir = Vec3::new(0.3, 0.2, 0.9).normalize();
        let base = box_project_dir(&probe, origin, base_dir);
        assert_unit(base, "base");
        // Small perturbations in direction and origin stay close to the base.
        for eps in [1e-4_f32, 1e-3, 1e-2] {
            let d = box_project_dir(
                &probe,
                origin + Vec3::new(eps, -eps, eps * 0.5),
                (base_dir + Vec3::new(eps, eps, -eps)).normalize(),
            );
            assert_unit(d, "perturbed");
            assert!(
                (d - base).length() < eps * 20.0,
                "continuity broken at eps {eps}: delta {}",
                (d - base).length()
            );
        }
    }

    #[test]
    fn reflection_probe_atlas_vram_budget_matches_rgba8_cubemaps() {
        let layers = hero_reflection_probes().len() as u32;
        assert_eq!(layers, 5);

        let std_bytes =
            ReflectionProbeAtlas::estimated_vram_bytes(REFLECTION_PROBE_ATLAS_STANDARD_RES, layers);
        assert_eq!(std_bytes, 128 * 128 * 4 * 6 * 5);
        assert!(
            std_bytes <= 2_600_000,
            "standard atlas exceeded 2.6 MB budget: {std_bytes} bytes"
        );

        let ultra_bytes =
            ReflectionProbeAtlas::estimated_vram_bytes(REFLECTION_PROBE_ATLAS_ULTRA_RES, layers);
        assert_eq!(ultra_bytes, 256 * 256 * 4 * 6 * 5);
        assert!(
            ultra_bytes <= 10_500_000,
            "ultra atlas exceeded 10.5 MB budget: {ultra_bytes} bytes"
        );

        assert_eq!(ReflectionProbeAtlas::estimated_vram_bytes(0, layers), 0);
        assert_eq!(ReflectionProbeAtlas::estimated_vram_bytes(128, 0), 0);
    }

    #[test]
    fn reflection_probe_atlas_is_lazy_before_allocation() {
        let mut std_atlas = ReflectionProbeAtlas::for_hero_probes(false);
        assert!(!std_atlas.is_allocated());
        assert_eq!(std_atlas.face_size(), REFLECTION_PROBE_ATLAS_STANDARD_RES);
        assert_eq!(std_atlas.layer_count(), 5);
        assert_eq!(std_atlas.allocated_vram_bytes(), 0);
        assert!(std_atlas.view().is_none());
        assert!(std_atlas.texture().is_none());
        std_atlas.release();
        assert!(!std_atlas.is_allocated());

        let ultra_atlas = ReflectionProbeAtlas::for_hero_probes(true);
        assert!(!ultra_atlas.is_allocated());
        assert_eq!(ultra_atlas.face_size(), REFLECTION_PROBE_ATLAS_ULTRA_RES);
        assert_eq!(ultra_atlas.layer_count(), 5);
        assert_eq!(ultra_atlas.allocated_vram_bytes(), 0);

        let clamped = ReflectionProbeAtlas::new(0, 5);
        assert_eq!(clamped.face_size(), REFLECTION_PROBE_ATLAS_STANDARD_RES);
    }
}
