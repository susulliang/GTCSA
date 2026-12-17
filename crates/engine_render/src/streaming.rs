//! Proximity texture residency.
//!
//! Every registered world material keeps a `128 x 128` mipmapped channel set
//! resident forever (`LowMip`). When the camera comes within
//! [`HIGH_RES_RADIUS`] the material is promoted to a full `1024 x 1024`
//! (`512 x 512` on `Performance`) channel set decoded by a single background
//! worker thread, and it is evicted back to the low mips once every draw that
//! references it is beyond [`EVICT_RADIUS`] (35 m of hysteresis).
//!
//! The main thread never decodes or builds mips: it only uploads at most
//! [`MAX_UPLOADS_PER_FRAME`] material sets per frame, which keeps the promotion
//! spike well under the 4 ms residency budget.

use glam::Vec3;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::material::{GammaTables, PbrMaterial, downsample_wrapped};
use crate::mesh::GpuMesh;
use crate::renderer::DrawCmd;

/// Always-resident low mip edge length in texels.
pub const LOW_MIP_SIZE: u32 = 128;
/// Streamed high-resolution edge length on `Standard`/`Ultra`.
pub const HIGH_RES_SIZE: u32 = 1024;
/// Streamed high-resolution edge length on `Performance`.
pub const HIGH_RES_SIZE_PERFORMANCE: u32 = 512;
/// Promote when a referencing draw is closer than this (Standard).
pub const HIGH_RES_RADIUS: f32 = 95.0;
/// Evict when every referencing draw is farther than this (35 m hysteresis).
pub const EVICT_RADIUS: f32 = 130.0;
/// Maximum material sets uploaded to the GPU in one frame.
pub const MAX_UPLOADS_PER_FRAME: usize = 2;
/// Maximum material sets evicted in one frame (dropping a texture is cheap, but
/// the bind-group swap still costs a little).
pub const MAX_EVICTIONS_PER_FRAME: usize = 8;

/// Residency state of one streamable material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidencyState {
    /// Only the `128 x 128` low mips are resident.
    LowOnly,
    /// A decode worker is producing the high-resolution channel set.
    LoadingHigh,
    /// High-resolution albedo/normal/ORM are resident.
    HighResident,
}

/// One level of a CPU-side mip chain, tightly packed RGBA8.
#[derive(Clone, Debug)]
pub struct MipLevel {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Full CPU mip chain for one texture channel, level 0 first.
#[derive(Clone, Debug, Default)]
pub struct MipChain {
    pub levels: Vec<MipLevel>,
}

impl MipChain {
    /// Builds the complete mip pyramid on the calling thread (the decode worker).
    ///
    /// Each level's buffer is moved, not copied, so a `1024 x 1024` chain costs one
    /// allocation and one downsampling pass per level.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8], srgb: bool) -> Self {
        let mut levels = Vec::new();
        let (mut w, mut h) = (width.max(1), height.max(1));
        let mut src = rgba.to_vec();
        let gamma = if srgb { Some(GammaTables::new()) } else { None };
        loop {
            if w == 1 && h == 1 {
                levels.push(MipLevel {
                    width: w,
                    height: h,
                    rgba: src,
                });
                break;
            }
            let dw = (w / 2).max(1);
            let dh = (h / 2).max(1);
            let mut dst = vec![0u8; (dw * dh * 4) as usize];
            downsample_wrapped(&src, w, h, &mut dst, dw, dh, gamma.as_ref());
            levels.push(MipLevel {
                width: w,
                height: h,
                rgba: src,
            });
            src = dst;
            w = dw;
            h = dh;
        }
        Self { levels }
    }

    pub fn level_count(&self) -> u32 {
        self.levels.len() as u32
    }

    /// Approximate VRAM footprint in bytes.
    pub fn bytes(&self) -> usize {
        self.levels.iter().map(|l| l.rgba.len()).sum()
    }
}

/// Decoded high-resolution channel set produced by the worker thread.
#[derive(Clone, Debug)]
pub struct DecodedPbrMips {
    pub material_id: usize,
    pub size: u32,
    pub albedo: MipChain,
    pub normal: MipChain,
    pub arm: MipChain,
    /// Wall time spent decoding + building mips on the worker thread.
    pub decode_ms: f32,
}

impl DecodedPbrMips {
    pub fn bytes(&self) -> usize {
        self.albedo.bytes() + self.normal.bytes() + self.arm.bytes()
    }
}

/// One decode request handed to the worker.
#[derive(Clone, Debug)]
pub struct DecodeJob {
    pub material_id: usize,
    pub dir: PathBuf,
    pub size: u32,
}

/// The single background decode worker every streamable material shares.
pub struct TextureDecodeWorker {
    tx: Option<Sender<DecodeJob>>,
    rx: Receiver<DecodedPbrMips>,
    handle: Option<JoinHandle<()>>,
}

impl TextureDecodeWorker {
    pub fn new() -> Self {
        let (job_tx, job_rx) = channel::<DecodeJob>();
        let (res_tx, res_rx) = channel::<DecodedPbrMips>();
        let handle = std::thread::Builder::new()
            .name("pbr-tex-decode".to_string())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let decoded = decode_job(&job);
                    if res_tx.send(decoded).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Self {
            tx: Some(job_tx),
            rx: res_rx,
            handle,
        }
    }

    pub fn request(&self, job: DecodeJob) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(job);
        }
    }

    /// Moves every finished decode into `out`; returns how many were drained.
    pub fn drain_into(&self, out: &mut Vec<DecodedPbrMips>) -> usize {
        let mut drained = 0;
        loop {
            match self.rx.try_recv() {
                Ok(decoded) => {
                    out.push(decoded);
                    drained += 1;
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        drained
    }
}

impl Default for TextureDecodeWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TextureDecodeWorker {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn decode_job(job: &DecodeJob) -> DecodedPbrMips {
    let start = Instant::now();
    let size = job.size.clamp(LOW_MIP_SIZE, 4096);
    let albedo = decode_channel(
        &job.dir,
        &["albedo.jpg", "albedo.png"],
        size,
        true,
        [140; 4],
    );
    let normal = decode_channel(
        &job.dir,
        &["normal.jpg", "normal.png"],
        size,
        false,
        [128, 128, 255, 255],
    );
    let arm = decode_channel(
        &job.dir,
        &["rough.jpg", "rough.png"],
        size,
        false,
        [255, 200, 0, 255],
    );
    DecodedPbrMips {
        material_id: job.material_id,
        size,
        albedo,
        normal,
        arm,
        decode_ms: start.elapsed().as_secs_f32() * 1000.0,
    }
}

fn decode_channel(
    dir: &Path,
    candidates: &[&str],
    max_edge: u32,
    srgb: bool,
    fallback: [u8; 4],
) -> MipChain {
    for name in candidates {
        let path = dir.join(name);
        if !path.exists() {
            continue;
        }
        if let Ok(img) = image::open(&path) {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            // Aspect-preserving fit: a 2:1 source such as
            // `brutalist_board_concrete` must not be squashed to a square, or the
            // material changes shape at the promotion boundary while the initial
            // low bind keeps its true aspect.
            let (tw, th) = fit_edge(w, h, max_edge);
            let data = if tw != w || th != h {
                let resized =
                    image::imageops::resize(&rgba, tw, th, image::imageops::FilterType::Triangle);
                resized.into_raw()
            } else {
                rgba.into_raw()
            };
            return MipChain::from_rgba(tw, th, &data, srgb);
        }
    }
    let solid = vec![fallback; (max_edge * max_edge) as usize].concat();
    MipChain::from_rgba(max_edge, max_edge, &solid, srgb)
}

/// Fits `(w, h)` inside a `max_edge` square without changing its aspect, and
/// never upscales. Returns at least `1 x 1`.
fn fit_edge(w: u32, h: u32, max_edge: u32) -> (u32, u32) {
    let (w, h) = (w.max(1), h.max(1));
    let longest = w.max(h).max(1);
    if longest <= max_edge {
        return (w, h);
    }
    let scale = max_edge as f32 / longest as f32;
    (
        ((w as f32 * scale).round() as u32).max(1),
        ((h as f32 * scale).round() as u32).max(1),
    )
}

/// CPU-side residency bookkeeping for one material.
#[derive(Clone, Debug)]
pub struct MaterialResidency {
    pub material_id: usize,
    pub dir: PathBuf,
    /// Closest distance from the camera to any draw using this material, this frame.
    pub min_distance_m: f32,
    pub state: ResidencyState,
    pub last_near_frame: u64,
    pub promotions: u32,
    pub evictions: u32,
}

/// GPU-free residency state machine. Kept separate from [`TextureResidency`] so
/// the promotion/eviction hysteresis and the per-frame upload budget can be
/// unit tested without an adapter.
pub struct ResidencyController {
    entries: Vec<MaterialResidency>,
    slot_of: std::collections::HashMap<usize, usize>,
    ready: Vec<usize>,
    in_flight: std::collections::HashSet<usize>,
    pub high_res_radius: f32,
    pub high_res_size: u32,
    pub frame: u64,
}

impl ResidencyController {
    pub fn new(high_res_radius: f32, high_res_size: u32) -> Self {
        Self {
            entries: Vec::new(),
            slot_of: std::collections::HashMap::new(),
            ready: Vec::new(),
            in_flight: std::collections::HashSet::new(),
            high_res_radius: if high_res_radius.is_finite() {
                high_res_radius.max(1.0)
            } else {
                HIGH_RES_RADIUS
            },
            high_res_size,
            frame: 0,
        }
    }

    pub fn register(&mut self, material_id: usize, dir: impl Into<PathBuf>) -> bool {
        if self.slot_of.contains_key(&material_id) {
            return false;
        }
        self.slot_of.insert(material_id, self.entries.len());
        self.entries.push(MaterialResidency {
            material_id,
            dir: dir.into(),
            min_distance_m: f32::INFINITY,
            state: ResidencyState::LowOnly,
            last_near_frame: 0,
            promotions: 0,
            evictions: 0,
        });
        true
    }

    pub fn has(&self, material_id: usize) -> bool {
        self.slot_of.contains_key(&material_id)
    }

    pub fn get(&self, material_id: usize) -> Option<&MaterialResidency> {
        self.slot_of.get(&material_id).map(|&i| &self.entries[i])
    }

    pub fn entries(&self) -> &[MaterialResidency] {
        &self.entries
    }

    /// Resets the per-frame minimum distances. Call once at the top of a frame.
    pub fn begin_frame(&mut self, frame: u64) {
        self.frame = frame;
        for e in &mut self.entries {
            e.min_distance_m = f32::INFINITY;
        }
    }

    /// Records the camera distance to one draw that references `material_id`.
    pub fn observe_distance(&mut self, material_id: usize, distance_m: f32) {
        let Some(&slot) = self.slot_of.get(&material_id) else {
            return;
        };
        let e = &mut self.entries[slot];
        if distance_m < e.min_distance_m {
            e.min_distance_m = distance_m;
        }
    }

    /// Materials that should start a high-resolution decode this frame.
    pub fn plan(&mut self) -> Vec<DecodeJob> {
        let mut jobs = Vec::new();
        let evict = self.evict_radius();
        let radius = self.high_res_radius;
        let size = self.high_res_size;
        let frame = self.frame;
        for e in &mut self.entries {
            match e.state {
                ResidencyState::LowOnly => {
                    if e.min_distance_m <= radius && !self.in_flight.contains(&e.material_id) {
                        self.in_flight.insert(e.material_id);
                        e.state = ResidencyState::LoadingHigh;
                        e.last_near_frame = frame;
                        jobs.push(DecodeJob {
                            material_id: e.material_id,
                            dir: e.dir.clone(),
                            size,
                        });
                    }
                }
                ResidencyState::LoadingHigh => {
                    // Walked away before the decode finished: stay low so the
                    // result is discarded instead of uploaded.
                    if e.min_distance_m > evict {
                        e.state = ResidencyState::LowOnly;
                    }
                }
                ResidencyState::HighResident => {}
            }
        }
        jobs
    }

    /// Marks a decoded payload as ready for upload.
    pub fn mark_decoded(&mut self, material_id: usize) {
        self.in_flight.remove(&material_id);
        let Some(&slot) = self.slot_of.get(&material_id) else {
            return;
        };
        let e = &mut self.entries[slot];
        if e.state == ResidencyState::LoadingHigh {
            e.last_near_frame = self.frame;
            if !self.ready.contains(&material_id) {
                self.ready.push(material_id);
            }
        }
    }

    /// Pops up to `max` decoded materials for GPU upload this frame.
    pub fn take_uploads(&mut self, max: usize) -> Vec<usize> {
        let take = max.min(self.ready.len());
        let ids: Vec<usize> = self.ready.drain(..take).collect();
        for &id in &ids {
            if let Some(&slot) = self.slot_of.get(&id) {
                let e = &mut self.entries[slot];
                if e.state == ResidencyState::LoadingHigh {
                    e.state = ResidencyState::HighResident;
                    e.promotions += 1;
                    e.last_near_frame = self.frame;
                }
            }
        }
        ids
    }

    /// Materials that fell outside the eviction radius and must drop their high
    /// resolution textures.
    pub fn take_evictions(&mut self, max: usize) -> Vec<usize> {
        let evict = self.evict_radius();
        let mut ids = Vec::new();
        for e in &mut self.entries {
            if ids.len() >= max {
                break;
            }
            if e.state == ResidencyState::HighResident && e.min_distance_m > evict {
                e.state = ResidencyState::LowOnly;
                e.evictions += 1;
                ids.push(e.material_id);
            }
        }
        ids
    }

    /// Decoded payloads that were never uploaded (state changed under us).
    pub fn take_discarded(&mut self) -> Vec<usize> {
        let mut dropped = Vec::new();
        let mut keep = Vec::with_capacity(self.ready.len());
        for &id in &self.ready {
            if self
                .get(id)
                .is_some_and(|e| e.state == ResidencyState::LoadingHigh)
            {
                keep.push(id);
            } else {
                dropped.push(id);
            }
        }
        self.ready = keep;
        dropped
    }

    pub fn evict_radius(&self) -> f32 {
        EVICT_RADIUS
    }

    pub fn resident_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.state == ResidencyState::HighResident)
            .count()
    }

    pub fn loading_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.state == ResidencyState::LoadingHigh)
            .count()
    }
}

/// GPU-side residency manager: owns the decode worker, the promotion/eviction
/// state machine and the streamed texture sets.
pub struct TextureResidency {
    pub controller: ResidencyController,
    worker: TextureDecodeWorker,
    slots: Vec<StreamedSlot>,
    pending: Vec<DecodedPbrMips>,
    frame_index: u64,
    pub last_upload_ms: f32,
    pub max_upload_ms: f32,
    pub uploads_total: usize,
    pub evictions_total: usize,
    pub resident_bytes: usize,
}

struct StreamedSlot {
    material_id: usize,
    textures: Option<crate::material::MaterialTextures>,
    bytes: usize,
}

impl TextureResidency {
    pub fn new(high_res_radius: f32, high_res_size: u32) -> Self {
        Self {
            controller: ResidencyController::new(high_res_radius, high_res_size),
            worker: TextureDecodeWorker::new(),
            slots: Vec::new(),
            pending: Vec::new(),
            frame_index: 0,
            last_upload_ms: 0.0,
            max_upload_ms: 0.0,
            uploads_total: 0,
            evictions_total: 0,
            resident_bytes: 0,
        }
    }

    pub fn set_quality(&mut self, high_res_radius: f32, high_res_size: u32) {
        self.controller.high_res_radius = if high_res_radius.is_finite() {
            high_res_radius.max(1.0)
        } else {
            HIGH_RES_RADIUS
        };
        self.controller.high_res_size = high_res_size;
    }

    /// Registers a material built with `PbrMaterial::from_dir_streaming`.
    /// Returns `false` (and does nothing) for procedural/solid materials.
    pub fn register(&mut self, material_id: usize, mat: &PbrMaterial) -> bool {
        let Some(dir) = mat.source_dir.clone() else {
            return false;
        };
        if mat.textures.is_none() {
            return false;
        }
        if !self.controller.register(material_id, dir) {
            return false;
        }
        self.slots.push(StreamedSlot {
            material_id,
            textures: None,
            bytes: 0,
        });
        true
    }

    /// Per-frame distance observation: the closest draw using each registered
    /// material decides its promotion/eviction state.
    pub fn observe_draws(&mut self, cam_pos: Vec3, draws: &[DrawCmd], meshes: &[GpuMesh]) {
        if self.controller.entries().is_empty() {
            return;
        }
        self.frame_index = self.frame_index.wrapping_add(1);
        self.controller.begin_frame(self.frame_index);
        for cmd in draws {
            if !self.controller.has(cmd.material_id) {
                continue;
            }
            let Some(mesh) = meshes.get(cmd.mesh_id) else {
                continue;
            };
            let (center, radius) = crate::renderer::world_sphere(cmd, mesh);
            let distance = (cam_pos.distance(center) - radius).max(0.0);
            self.controller.observe_distance(cmd.material_id, distance);
        }
    }

    /// Drains finished decodes, then uploads at most
    /// [`MAX_UPLOADS_PER_FRAME`] material sets and evicts the rest.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        materials: &mut [PbrMaterial],
    ) {
        let start = Instant::now();
        self.worker.drain_into(&mut self.pending);
        for job in self.controller.plan() {
            self.worker.request(job);
        }
        for id in self.controller.take_discarded() {
            self.pending.retain(|p| p.material_id != id);
        }

        let uploads = self.controller.take_uploads(MAX_UPLOADS_PER_FRAME);
        for id in uploads {
            let Some(pos) = self.pending.iter().position(|p| p.material_id == id) else {
                continue;
            };
            let decoded = self.pending.remove(pos);
            let Some(set) = upload_high_set(device, queue, &decoded) else {
                continue;
            };
            if let Some(mat) = materials.get_mut(id) {
                // Rebuild over the promoted channels while keeping the material's
                // packed surface mask (workstream I) bound.
                mat.bind_group = crate::material::MaterialTextures::bind_group(
                    device,
                    queue,
                    layout,
                    &set,
                    mat.mask.as_ref(),
                );
            }
            if let Some(slot) = self.slots.iter_mut().find(|s| s.material_id == id) {
                if let Some(old) = slot.textures.replace(set) {
                    self.resident_bytes = self.resident_bytes.saturating_sub(slot.bytes);
                    drop(old);
                }
                slot.bytes = decoded.bytes();
                self.resident_bytes += slot.bytes;
            }
            self.uploads_total += 1;
        }

        for id in self.controller.take_evictions(MAX_EVICTIONS_PER_FRAME) {
            let Some(slot) = self.slots.iter_mut().find(|s| s.material_id == id) else {
                continue;
            };
            if let Some(old) = slot.textures.take() {
                self.resident_bytes = self.resident_bytes.saturating_sub(slot.bytes);
                slot.bytes = 0;
                drop(old);
            }
            // Restore the always-resident 128² mips from the retained textures.
            if let Some(mat) = materials.get_mut(id) {
                if let Some(tex) = mat.textures.as_ref() {
                    mat.bind_group = crate::material::MaterialTextures::bind_group(
                        device,
                        queue,
                        layout,
                        tex,
                        mat.mask.as_ref(),
                    );
                }
            }
            self.evictions_total += 1;
        }

        self.last_upload_ms = start.elapsed().as_secs_f32() * 1000.0;
        if self.last_upload_ms > self.max_upload_ms {
            self.max_upload_ms = self.last_upload_ms;
        }
    }

    pub fn resident_count(&self) -> usize {
        self.controller.resident_count()
    }

    pub fn loading_count(&self) -> usize {
        self.controller.loading_count()
    }
}

fn upload_high_set(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    decoded: &DecodedPbrMips,
) -> Option<crate::material::MaterialTextures> {
    let albedo = upload_mip_chain(device, queue, "stream_alb", &decoded.albedo, true);
    let normal = upload_mip_chain(device, queue, "stream_nrm", &decoded.normal, false);
    let arm = upload_mip_chain(device, queue, "stream_arm", &decoded.arm, false);
    Some(crate::material::MaterialTextures {
        albedo,
        normal,
        arm,
    })
}

fn upload_mip_chain(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    chain: &MipChain,
    srgb: bool,
) -> wgpu::Texture {
    let level0 = chain.levels.first().cloned().unwrap_or(MipLevel {
        width: 1,
        height: 1,
        rgba: vec![0u8; 4],
    });
    let levels = chain.level_count().max(1);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: level0.width.max(1),
            height: level0.height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (i, level) in chain.levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: i as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &level.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * level.width.max(1)),
                rows_per_image: Some(level.height.max(1)),
            },
            wgpu::Extent3d {
                width: level.width.max(1),
                height: level.height.max(1),
                depth_or_array_layers: 1,
            },
        );
    }
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_mip_stays_resident_when_every_referencing_draw_is_far() {
        let mut c = ResidencyController::new(HIGH_RES_RADIUS, HIGH_RES_SIZE);
        assert!(c.register(3, "/tmp/none"));
        assert!(
            !c.register(3, "/tmp/none"),
            "duplicate registration is a no-op"
        );

        c.begin_frame(0);
        c.observe_distance(3, 400.0);
        assert!(c.plan().is_empty());
        assert_eq!(c.get(3).unwrap().state, ResidencyState::LowOnly);
        assert_eq!(c.resident_count(), 0);
    }

    #[test]
    fn promotes_within_ninety_five_metres_and_evicts_beyond_one_thirty() {
        let mut c = ResidencyController::new(HIGH_RES_RADIUS, HIGH_RES_SIZE);
        c.register(7, "/tmp/none");

        // 95 m: promote, decode finishes, upload happens.
        c.begin_frame(1);
        c.observe_distance(7, 95.0);
        let jobs = c.plan();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].size, HIGH_RES_SIZE);
        assert_eq!(c.get(7).unwrap().state, ResidencyState::LoadingHigh);

        c.mark_decoded(7);
        assert_eq!(c.take_uploads(MAX_UPLOADS_PER_FRAME), vec![7]);
        let e = c.get(7).unwrap();
        assert_eq!(e.state, ResidencyState::HighResident);
        assert_eq!((e.promotions, e.evictions), (1, 0));

        // 120 m is inside the 35 m hysteresis band: still resident, no thrash.
        c.begin_frame(2);
        c.observe_distance(7, 120.0);
        assert!(c.plan().is_empty());
        assert!(c.take_evictions(MAX_EVICTIONS_PER_FRAME).is_empty());
        assert_eq!(c.get(7).unwrap().state, ResidencyState::HighResident);

        // 131 m evicts back to the always-resident low mips.
        c.begin_frame(3);
        c.observe_distance(7, 131.0);
        assert_eq!(c.take_evictions(MAX_EVICTIONS_PER_FRAME), vec![7]);
        assert_eq!(c.get(7).unwrap().state, ResidencyState::LowOnly);
        assert_eq!(c.get(7).unwrap().evictions, 1);
    }

    #[test]
    fn uploads_are_budgeted_to_two_materials_per_frame() {
        let mut c = ResidencyController::new(HIGH_RES_RADIUS, HIGH_RES_SIZE);
        for id in 0..5 {
            c.register(id, "/tmp/none");
        }
        c.begin_frame(1);
        for id in 0..5 {
            c.observe_distance(id, 10.0);
        }
        assert_eq!(c.plan().len(), 5);
        for id in 0..5 {
            c.mark_decoded(id);
        }
        assert_eq!(c.take_uploads(MAX_UPLOADS_PER_FRAME).len(), 2);
        assert_eq!(c.take_uploads(MAX_UPLOADS_PER_FRAME).len(), 2);
        assert_eq!(c.take_uploads(MAX_UPLOADS_PER_FRAME).len(), 1);
        assert_eq!(c.resident_count(), 5);
    }

    #[test]
    fn walking_away_mid_decode_cancels_the_promotion() {
        let mut c = ResidencyController::new(HIGH_RES_RADIUS, HIGH_RES_SIZE);
        c.register(9, "/tmp/none");
        c.begin_frame(1);
        c.observe_distance(9, 40.0);
        assert_eq!(c.plan().len(), 1);

        c.begin_frame(2);
        c.observe_distance(9, 200.0);
        assert!(c.plan().is_empty());
        assert_eq!(c.get(9).unwrap().state, ResidencyState::LowOnly);

        // The late worker result must not upload.
        c.mark_decoded(9);
        assert!(c.take_uploads(MAX_UPLOADS_PER_FRAME).is_empty());
        assert_eq!(c.resident_count(), 0);
    }

    #[test]
    fn decode_worker_builds_full_res_mip_chains_off_the_main_thread() {
        let dir = std::env::temp_dir().join(format!("gtcsa_stream_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, px) in [
            ("albedo.png", [200u8, 40, 30, 255]),
            ("normal.png", [128, 128, 255, 255]),
            ("rough.png", [255, 90, 10, 255]),
        ] {
            // The worker no longer upscales, so exercise the full-resolution path
            // with a source that really is HIGH_RES_SIZE wide.
            let img = image::RgbaImage::from_pixel(HIGH_RES_SIZE, HIGH_RES_SIZE, image::Rgba(px));
            img.save(dir.join(name)).unwrap();
        }

        let worker = TextureDecodeWorker::new();
        worker.request(DecodeJob {
            material_id: 11,
            dir: dir.clone(),
            size: HIGH_RES_SIZE,
        });

        let mut out = Vec::new();
        let deadline = Instant::now() + std::time::Duration::from_secs(20);
        while out.is_empty() && Instant::now() < deadline {
            worker.drain_into(&mut out);
            if out.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        assert_eq!(out.len(), 1, "decode worker produced no result");
        let d = &out[0];
        assert_eq!(d.material_id, 11);
        assert_eq!(d.size, HIGH_RES_SIZE);
        // 1024 -> 512 -> ... -> 1 = 11 levels for each channel.
        assert_eq!(d.albedo.level_count(), 11);
        assert_eq!(d.albedo.levels[0].width, HIGH_RES_SIZE);
        assert_eq!(
            d.albedo.levels[0].rgba.len(),
            (HIGH_RES_SIZE * HIGH_RES_SIZE * 4) as usize
        );
        assert_eq!(d.normal.levels[1].width, HIGH_RES_SIZE / 2);
        // Already decoded on the worker thread, so the main thread only uploads.
        println!(
            "[residency] decoded material {} at {}², {} mips/channel, {:.2} ms on worker, {:.1} KiB/channel",
            d.material_id,
            d.size,
            d.albedo.level_count(),
            d.decode_ms,
            d.albedo.bytes() as f32 / 1024.0
        );
        assert!(d.decode_ms >= 0.0);
        assert!(d.bytes() > 3 * (HIGH_RES_SIZE * HIGH_RES_SIZE * 4) as usize / 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_texture_files_fall_back_to_solid_channels() {
        let chain = decode_channel(
            Path::new("/tmp/definitely_missing_gtcsa_dir"),
            &["albedo.png"],
            64,
            true,
            [10, 20, 30, 255],
        );
        assert_eq!(chain.levels[0].width, 64);
        assert_eq!(&chain.levels[0].rgba[..4], &[10, 20, 30, 255]);
        assert_eq!(chain.level_count(), 7); // 64..1
    }

    /// v0.2.7 A2 defect 2: the streamed high-resolution set forced every source
    /// to a square, so a 2:1 pack changed aspect at the 95 m promotion while the
    /// initial low bind kept its true aspect.
    #[test]
    fn promotion_preserves_the_source_aspect_for_non_square_packs() {
        let dir = std::env::temp_dir().join(format!("gtcsa_aspect_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // `brutalist_board_concrete` ships 1024x512 albedo/normal.
        let image = image::RgbaImage::from_pixel(1024, 512, image::Rgba([120, 110, 100, 255]));
        image.save(dir.join("albedo.png")).unwrap();

        let high = decode_channel(&dir, &["albedo.png"], HIGH_RES_SIZE, true, [0; 4]);
        assert_eq!(
            (high.levels[0].width, high.levels[0].height),
            (1024, 512),
            "promotion must not squash a 2:1 source to a square"
        );
        assert_eq!(
            (high.levels[1].width, high.levels[1].height),
            (512, 256),
            "every mip level keeps the source aspect"
        );

        // The always-resident low bind must agree with the promoted set.
        let low = decode_channel(&dir, &["albedo.png"], LOW_MIP_SIZE, true, [0; 4]);
        assert_eq!((low.levels[0].width, low.levels[0].height), (128, 64));
        let low_aspect = low.levels[0].width as f32 / low.levels[0].height as f32;
        let high_aspect = high.levels[0].width as f32 / high.levels[0].height as f32;
        assert!(
            (low_aspect - high_aspect).abs() < 1e-6,
            "near and far binds disagree on aspect: {low_aspect} vs {high_aspect}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A source smaller than the promotion edge is never upscaled.
    #[test]
    fn promotion_never_upscales_a_small_source() {
        let dir = std::env::temp_dir().join(format!("gtcsa_small_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbaImage::from_pixel(256, 128, image::Rgba([90, 90, 90, 255]))
            .save(dir.join("albedo.png"))
            .unwrap();

        let chain = decode_channel(&dir, &["albedo.png"], HIGH_RES_SIZE, true, [0; 4]);
        assert_eq!((chain.levels[0].width, chain.levels[0].height), (256, 128));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
