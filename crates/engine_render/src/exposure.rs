//! v0.3.1 WS-P3D: GPU auto-exposure.
//!
//! [`ExposurePass`] runs a three-step luminance reduction on the GPU and keeps
//! the adapted eye exposure in a 1x1 `Rgba16Float` ping-pong texture:
//!
//! 1. `fs_luma`   full-res HDR -> 64x64 `Rgba16Float` (log2 luminance),
//! 2. `fs_reduce` 64x64 -> 8x8 `Rgba16Float` (mean log2 luminance),
//! 3. `fs_adapt`  8x8 -> 1x1 `Rgba16Float` (linear exposure multiplier).
//!
//! The composite pass (`post_tonemap_fxaa.wgsl`) samples the current 1x1 target
//! and applies it before the tonemap when auto-exposure is enabled, so the eye
//! adaptation never needs a CPU readback.
//!
//! Adaptation is exponential in time with asymmetric time constants:
//!
//! * [`EXPOSURE_TAU_BRIGHTEN`] = 1.5 s when the scene becomes brighter
//!   (target exposure < current -> the iris closes),
//! * [`EXPOSURE_TAU_DARKEN`] = 3.0 s when the scene becomes darker
//!   (target exposure > current -> the iris opens).
//!
//! Target exposure in EV stops is `log2(key) - mean_log2_luma + bias`, clamped
//! to `[ev_min, ev_max]` and then to `[min_exposure, max_exposure]`
//! (`MIN_EXPOSURE..MAX_EXPOSURE` from `post.rs`). The first frame after
//! creation / re-enable snaps to the target, and an exposure lock pins the
//! output value for deterministic captures.
//!
//! Memory: 64x64 + 8x8 + 2 x 1x1 `Rgba16Float` = ~33 KB total.

use crate::features::ExposureState;
use bytemuck::{Pod, Zeroable};

const EXPOSURE_WGSL: &str = include_str!("../../../assets/shaders/exposure.wgsl");

/// Side length of the first luminance reduction target.
pub const LUMA_SIZE: u32 = 64;
/// Side length of the second luminance reduction target.
pub const REDUCE_SIZE: u32 = 8;
/// Mid-grey key luminance the log-average is mapped onto (0.18 = 18 % grey).
pub const EXPOSURE_KEY: f32 = 0.18;
/// Time constant (seconds) when the scene gets brighter (exposure decreases).
pub const EXPOSURE_TAU_BRIGHTEN: f32 = 1.5;
/// Time constant (seconds) when the scene gets darker (exposure increases).
pub const EXPOSURE_TAU_DARKEN: f32 = 3.0;
/// Lower/upper linear exposure bounds shared with the composite clamp.
pub const EXPOSURE_MIN_LINEAR: f32 = 0.05;
pub const EXPOSURE_MAX_LINEAR: f32 = 8.0;

/// GPU uniform block matching `ExposureUniforms` in `exposure.wgsl` (64 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ExposureUniforms {
    /// `x = dt (s)`, `y = bias (EV)`, `z = ev_min`, `w = ev_max`.
    pub params0: [f32; 4],
    /// `x = tau_brighten`, `y = tau_darken`, `z = min_exposure`, `w = max_exposure`.
    pub params1: [f32; 4],
    /// `x = snap`, `y = lock_on`, `z = lock_exposure`, `w = enabled`.
    pub params2: [f32; 4],
    /// `x = key luminance`, reserved otherwise.
    pub params3: [f32; 4],
}

impl Default for ExposureUniforms {
    fn default() -> Self {
        Self {
            params0: [0.0, 0.0, -8.0, 8.0],
            params1: [
                EXPOSURE_TAU_BRIGHTEN,
                EXPOSURE_TAU_DARKEN,
                EXPOSURE_MIN_LINEAR,
                EXPOSURE_MAX_LINEAR,
            ],
            params2: [1.0, 0.0, 1.0, 0.0],
            params3: [EXPOSURE_KEY, 0.0, 0.0, 0.0],
        }
    }
}

/// Converts an exposure in EV stops (log2 domain) into a linear multiplier.
pub fn exposure_ev_to_linear(ev: f32) -> f32 {
    if ev.is_finite() {
        ev.exp2().clamp(EXPOSURE_MIN_LINEAR, EXPOSURE_MAX_LINEAR)
    } else {
        1.0
    }
}

/// Converts a linear exposure multiplier into EV stops.
pub fn exposure_linear_to_ev(exposure: f32) -> f32 {
    if exposure.is_finite() && exposure > 0.0 {
        exposure.log2()
    } else {
        0.0
    }
}

/// Target linear exposure from the scene's mean log2 luminance.
///
/// `ev = log2(key) - avg_log2_luma + bias`, clamped to the state's
/// `[ev_min, ev_max]` window and then converted to linear and clamped to the
/// display-safe `[0.05, 8.0]` range. Non-finite inputs fall back to 1.0.
pub fn target_exposure_from_log_luma(avg_log2_luma: f32, state: &ExposureState) -> f32 {
    let state = state.sanitized();
    let log_luma = if avg_log2_luma.is_finite() {
        avg_log2_luma
    } else {
        EXPOSURE_KEY.log2()
    };
    let ev = (EXPOSURE_KEY.log2() - log_luma + state.bias).clamp(state.ev_min, state.ev_max);
    if ev.is_finite() {
        ev.exp2().clamp(EXPOSURE_MIN_LINEAR, EXPOSURE_MAX_LINEAR)
    } else {
        1.0
    }
}

/// Target linear exposure from a linear average luminance (convenience wrapper).
pub fn target_exposure_from_luma(avg_luma: f32, state: &ExposureState) -> f32 {
    let l = if avg_luma.is_finite() && avg_luma > 0.0 {
        avg_luma
    } else {
        1e-4
    };
    target_exposure_from_log_luma(l.log2(), state)
}

/// One exponential adaptation step: `mix(current, target, 1 - exp(-dt / tau))`.
///
/// `tau` is [`EXPOSURE_TAU_BRIGHTEN`] when `target < current` (scene got
/// brighter, iris closes) and [`EXPOSURE_TAU_DARKEN`] otherwise. A zero,
/// negative or non-finite `dt` never moves the exposure; a huge `dt` lands
/// exactly on `target`; non-finite inputs fall back to a safe value.
pub fn adapt_ev(current: f32, target: f32, dt: f32) -> f32 {
    let current = if current.is_finite() {
        current.clamp(EXPOSURE_MIN_LINEAR, EXPOSURE_MAX_LINEAR)
    } else {
        1.0
    };
    let target = if target.is_finite() {
        target.clamp(EXPOSURE_MIN_LINEAR, EXPOSURE_MAX_LINEAR)
    } else {
        current
    };
    if !dt.is_finite() || dt <= 0.0 {
        return current;
    }
    let tau = if target < current {
        EXPOSURE_TAU_BRIGHTEN
    } else {
        EXPOSURE_TAU_DARKEN
    };
    let k = 1.0 - (-dt / tau).exp();
    (current + (target - current) * k).clamp(EXPOSURE_MIN_LINEAR, EXPOSURE_MAX_LINEAR)
}

/// Fills the GPU uniform block from the CPU-side state. Kept pure so it can be
/// unit-tested without a GPU.
pub fn build_exposure_uniforms(
    state: &ExposureState,
    dt: f32,
    snap: bool,
    lock: Option<f32>,
    enabled: bool,
) -> ExposureUniforms {
    let state = state.sanitized();
    let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
    let (lock_on, lock_value) = match lock {
        Some(v) if v.is_finite() => (1.0, v.clamp(EXPOSURE_MIN_LINEAR, EXPOSURE_MAX_LINEAR)),
        _ => (0.0, 1.0),
    };
    ExposureUniforms {
        params0: [dt, state.bias, state.ev_min, state.ev_max],
        params1: [
            EXPOSURE_TAU_BRIGHTEN,
            EXPOSURE_TAU_DARKEN,
            EXPOSURE_MIN_LINEAR,
            EXPOSURE_MAX_LINEAR,
        ],
        params2: [
            if snap { 1.0 } else { 0.0 },
            lock_on,
            lock_value,
            if enabled { 1.0 } else { 0.0 },
        ],
        params3: [EXPOSURE_KEY, 0.0, 0.0, 0.0],
    }
}

/// Self-contained GPU exposure pass (luminance reduction + adaptation).
pub struct ExposurePass {
    luma_tex: wgpu::Texture,
    luma_view: wgpu::TextureView,
    reduce_tex: wgpu::Texture,
    reduce_view: wgpu::TextureView,
    exposure_tex: [wgpu::Texture; 2],
    exposure_view: [wgpu::TextureView; 2],
    /// Index of the target holding the latest (current-frame) exposure.
    parity: usize,
    bgl: wgpu::BindGroupLayout,
    luma_pipeline: wgpu::RenderPipeline,
    reduce_pipeline: wgpu::RenderPipeline,
    adapt_pipeline: wgpu::RenderPipeline,
    luma_bg: Option<wgpu::BindGroup>,
    reduce_bg: wgpu::BindGroup,
    adapt_bg: [wgpu::BindGroup; 2],
    uniform_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// `false` until the first adapted frame; `prepare` then snaps to the target.
    pub initialized: bool,
}

impl ExposurePass {
    /// Creates the pass bound to the scene HDR view it should measure.
    pub fn new(device: &wgpu::Device, hdr_view: &wgpu::TextureView) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("exposure_bgl"),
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
                tex_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_entry(3),
                tex_entry(4),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("exposure.wgsl"),
            source: wgpu::ShaderSource::Wgsl(EXPOSURE_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("exposure_pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let make = |label: &str, entry: &str| {
            make_fs_pipeline(
                device,
                label,
                &layout,
                &shader,
                entry,
                wgpu::TextureFormat::Rgba16Float,
            )
        };
        let luma_pipeline = make("exposure_luma", "fs_luma");
        let reduce_pipeline = make("exposure_reduce", "fs_reduce");
        let adapt_pipeline = make("exposure_adapt", "fs_adapt");

        let (luma_tex, luma_view) = create_target(device, "exposure_luma", LUMA_SIZE, LUMA_SIZE);
        let (reduce_tex, reduce_view) =
            create_target(device, "exposure_reduce", REDUCE_SIZE, REDUCE_SIZE);
        let (e0_tex, e0_view) = create_target(device, "exposure_eye_0", 1, 1);
        let (e1_tex, e1_view) = create_target(device, "exposure_eye_1", 1, 1);

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("exposure_uniforms"),
            size: std::mem::size_of::<ExposureUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("exposure_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let make_bg = |label: &str,
                       src: &wgpu::TextureView,
                       luma: &wgpu::TextureView,
                       prev: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(luma),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(prev),
                    },
                ],
            })
        };

        // The luma pass writes `luma_view`, so its bind group must NOT also
        // bind `luma_view` as a sampled resource (wgpu rejects RESOURCE +
        // COLOR_TARGET in one render pass). Bind the 1x1 eye target instead;
        // `fs_luma` never samples bindings 3/4.
        let luma_bg = Some(make_bg("exposure_luma_bg", hdr_view, &e0_view, &e0_view));
        let reduce_bg = make_bg("exposure_reduce_bg", &luma_view, &luma_view, &e0_view);
        // adapt_bg[i] reads exposure target i and writes target 1 - i.
        let adapt_bg = [
            make_bg("exposure_adapt_bg_0", &luma_view, &reduce_view, &e0_view),
            make_bg("exposure_adapt_bg_1", &luma_view, &reduce_view, &e1_view),
        ];

        Self {
            luma_tex,
            luma_view,
            reduce_tex,
            reduce_view,
            exposure_tex: [e0_tex, e1_tex],
            exposure_view: [e0_view, e1_view],
            parity: 0,
            bgl,
            luma_pipeline,
            reduce_pipeline,
            adapt_pipeline,
            luma_bg,
            reduce_bg,
            adapt_bg,
            uniform_buf,
            sampler,
            initialized: false,
        }
    }

    /// Rebinds the luminance pass to a new HDR scene view (resize / target swap).
    pub fn set_hdr_view(&mut self, device: &wgpu::Device, hdr_view: &wgpu::TextureView) {
        self.luma_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("exposure_luma_bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    // Placeholder, never `luma_view`: this pass renders INTO
                    // `luma_view` (no RESOURCE/COLOR_TARGET aliasing).
                    resource: wgpu::BindingResource::TextureView(&self.exposure_view[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.exposure_view[0]),
                },
            ],
        }));
    }

    /// Uploads the adaptation uniforms for this frame.
    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        state: &ExposureState,
        dt: f32,
        lock: Option<f32>,
        enabled: bool,
    ) {
        if !enabled {
            // Next time auto-exposure is switched on it snaps to the scene.
            self.initialized = false;
            return;
        }
        let snap = !self.initialized;
        let uniforms = build_exposure_uniforms(state, dt, snap, lock, enabled);
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
    }

    /// Encodes the three reduction/adaptation passes. Call after the scene HDR
    /// is final (post viewmodel) and before `render_composite`.
    pub fn encode(&mut self, encoder: &mut wgpu::CommandEncoder, enabled: bool) {
        if !enabled {
            return;
        }
        if let Some(bg) = &self.luma_bg {
            run_pass(
                encoder,
                "exposure_luma",
                &self.luma_view,
                &self.luma_pipeline,
                bg,
            );
        }
        run_pass(
            encoder,
            "exposure_reduce",
            &self.reduce_view,
            &self.reduce_pipeline,
            &self.reduce_bg,
        );
        let prev = self.parity;
        let next = 1 - prev;
        run_pass(
            encoder,
            "exposure_adapt",
            &self.exposure_view[next],
            &self.adapt_pipeline,
            &self.adapt_bg[prev],
        );
        self.parity = next;
        self.initialized = true;
    }

    /// The 1x1 exposure target holding the current frame's linear exposure.
    pub fn exposure_view(&self) -> &wgpu::TextureView {
        &self.exposure_view[self.parity]
    }

    /// The 1x1 exposure target for a given ping-pong parity (used to prebuild
    /// the composite bind groups that must not be allocated per frame).
    pub fn exposure_view_for(&self, parity: usize) -> &wgpu::TextureView {
        &self.exposure_view[parity & 1]
    }

    /// Forgets the adapted state so the next frame snaps to its target.
    pub fn reset(&mut self) {
        self.initialized = false;
    }

    /// Current ping-pong parity (0 or 1); the composite bind groups mirror it.
    pub fn parity(&self) -> usize {
        self.parity
    }

    /// Texture handles kept alive for the views above.
    pub fn textures(&self) -> [&wgpu::Texture; 4] {
        [
            &self.luma_tex,
            &self.reduce_tex,
            &self.exposure_tex[0],
            &self.exposure_tex[1],
        ]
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

fn create_target(
    device: &wgpu::Device,
    label: &'static str,
    w: u32,
    h: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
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

fn make_fs_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn run_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bg: &wgpu::BindGroup,
) {
    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    rpass.set_pipeline(pipeline);
    rpass.set_bind_group(0, bg, &[]);
    rpass.draw(0..3, 0..1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::naga::front::wgsl;
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

    #[test]
    fn exposure_wgsl_parses_and_validates() {
        let module = wgsl::parse_str(EXPOSURE_WGSL).unwrap_or_else(|e| {
            panic!(
                "exposure.wgsl parse failed:\n{}",
                e.emit_to_string(EXPOSURE_WGSL)
            )
        });
        let mut validator = Validator::new(ValidationFlags::all(), Capabilities::all());
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("exposure.wgsl validation failed: {e:?}"));
    }

    #[test]
    fn uniform_block_is_64_bytes() {
        assert_eq!(std::mem::size_of::<ExposureUniforms>(), 64);
        assert_eq!(std::mem::size_of::<ExposureUniforms>() % 16, 0);
    }

    #[test]
    fn ev_and_linear_round_trip_and_clamp() {
        for ev in [-1.0f32, 0.0, 1.0, 2.0, 3.0] {
            let lin = exposure_ev_to_linear(ev);
            assert!((lin - 2f32.powf(ev)).abs() < 1e-5, "ev {ev}");
            assert!((exposure_linear_to_ev(lin) - ev).abs() < 1e-5);
        }
        assert_eq!(exposure_ev_to_linear(-50.0), EXPOSURE_MIN_LINEAR);
        assert_eq!(exposure_ev_to_linear(50.0), EXPOSURE_MAX_LINEAR);
        assert_eq!(exposure_ev_to_linear(f32::NAN), 1.0);
        assert_eq!(exposure_linear_to_ev(-1.0), 0.0);
        assert_eq!(exposure_linear_to_ev(f32::NAN), 0.0);
    }

    #[test]
    fn target_exposure_maps_mid_grey_to_one_and_respects_bias_and_window() {
        let state = ExposureState::default();
        // Scene log-average == key -> target exposure 1.0.
        let target = target_exposure_from_log_luma(EXPOSURE_KEY.log2(), &state);
        assert!((target - 1.0).abs() < 1e-5);
        // Brighter scene -> lower exposure; darker scene -> higher exposure.
        let bright = target_exposure_from_log_luma(2.0, &state);
        let dark = target_exposure_from_log_luma(-4.0, &state);
        assert!(bright < 1.0 && dark > 1.0);
        // +1 EV bias doubles exposure, -1 EV halves it.
        let plus = ExposureState { bias: 1.0, ..state };
        let minus = ExposureState {
            bias: -1.0,
            ..state
        };
        assert!(
            (target_exposure_from_log_luma(0.0, &plus)
                - 2.0 * target_exposure_from_log_luma(0.0, &state))
            .abs()
                < 1e-4
        );
        assert!(
            (target_exposure_from_log_luma(0.0, &minus)
                - 0.5 * target_exposure_from_log_luma(0.0, &state))
            .abs()
                < 1e-4
        );
        // EV window clamps the result.
        let narrow = ExposureState {
            ev_min: -1.0,
            ev_max: 1.0,
            ..state
        };
        let hi = target_exposure_from_log_luma(-10.0, &narrow);
        let lo = target_exposure_from_log_luma(10.0, &narrow);
        assert!((hi - 2.0).abs() < 1e-4);
        assert!((lo - 0.5).abs() < 1e-4);
        // Non-finite luma never yields a non-finite exposure.
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let e = target_exposure_from_log_luma(bad, &state);
            assert!(e.is_finite());
            assert!((EXPOSURE_MIN_LINEAR..=EXPOSURE_MAX_LINEAR).contains(&e));
        }
        // Linear wrapper agrees with the log version.
        let a = target_exposure_from_luma(0.18, &state);
        let b = target_exposure_from_log_luma(0.18f32.log2(), &state);
        assert!((a - b).abs() < 1e-5);
        assert_eq!(
            target_exposure_from_luma(0.0, &state),
            target_exposure_from_log_luma(-16.0, &state).max(EXPOSURE_MIN_LINEAR)
        );
    }

    #[test]
    fn adaptation_is_exponential_and_asymmetric() {
        // 1 - exp(-dt/tau) at tau = 1.5 s: after one tau ~63.2 % of the way.
        let cur = 2.0f32;
        let target = 1.0f32; // darker image target -> scene brighter -> tau 1.5
        let step = adapt_ev(cur, target, EXPOSURE_TAU_BRIGHTEN);
        let expected = cur + (target - cur) * (1.0 - (-1.0f32).exp());
        assert!((step - expected).abs() < 1e-5);
        assert!(step < cur && step > target);

        // Brightening response (target < current) is faster than darkening
        // response (target > current) for the same delta and dt.
        let down = cur - adapt_ev(cur, target, 0.25);
        let up = adapt_ev(target, cur, 0.25) - target;
        assert!(down > up, "down {down} should exceed up {up}");

        // Zero / negative / NaN dt never moves; huge dt lands on target.
        assert_eq!(adapt_ev(cur, target, 0.0), cur);
        assert_eq!(adapt_ev(cur, target, -1.0), cur);
        assert_eq!(adapt_ev(cur, target, f32::NAN), cur);
        assert_eq!(adapt_ev(cur, target, 1.0e6), target);

        // Repeated steps converge monotonically and stay finite.
        let mut e = 4.0f32;
        for _ in 0..600 {
            let next = adapt_ev(e, 0.5, 1.0 / 60.0);
            assert!(next.is_finite() && next <= e && next >= 0.5);
            e = next;
        }
        assert!((e - 0.5).abs() < 0.01);

        // Degenerate inputs never produce NaN/inf.
        for (c, t) in [
            (f32::NAN, 1.0),
            (1.0, f32::NAN),
            (f32::INFINITY, 0.0),
            (-5.0, 1000.0),
        ] {
            let out = adapt_ev(c, t, 0.016);
            assert!(out.is_finite());
            assert!((EXPOSURE_MIN_LINEAR..=EXPOSURE_MAX_LINEAR).contains(&out));
        }
    }

    #[test]
    fn uniform_builder_sets_snap_lock_and_sanitises() {
        let state = ExposureState {
            exposure: 0.0,
            ev_min: -3.0,
            ev_max: 3.0,
            bias: 0.5,
        };
        let u = build_exposure_uniforms(&state, 0.016, true, None, true);
        assert_eq!(u.params0, [0.016, 0.5, -3.0, 3.0]);
        assert_eq!(
            u.params1,
            [
                EXPOSURE_TAU_BRIGHTEN,
                EXPOSURE_TAU_DARKEN,
                EXPOSURE_MIN_LINEAR,
                EXPOSURE_MAX_LINEAR
            ]
        );
        assert_eq!(u.params2[0], 1.0);
        assert_eq!(u.params2[1], 0.0);
        assert_eq!(u.params3[0], EXPOSURE_KEY);

        let locked = build_exposure_uniforms(&state, -1.0, false, Some(0.7), true);
        assert_eq!(locked.params0[0], 0.0, "negative dt clamped to 0");
        assert_eq!(locked.params2[0], 0.0);
        assert_eq!(locked.params2[1], 1.0);
        assert!((locked.params2[2] - 0.7).abs() < 1e-6);

        // Out-of-range lock is clamped; non-finite lock disables locking.
        let clamped = build_exposure_uniforms(&state, 0.0, false, Some(100.0), true);
        assert_eq!(clamped.params2[2], EXPOSURE_MAX_LINEAR);
        let bad_lock = build_exposure_uniforms(&state, 0.0, false, Some(f32::NAN), true);
        assert_eq!(bad_lock.params2[1], 0.0);

        // Non-finite dt and bias sanitise.
        let weird_state = ExposureState {
            exposure: f32::NAN,
            ev_min: 4.0,
            ev_max: -4.0,
            bias: f32::INFINITY,
        };
        let u = build_exposure_uniforms(&weird_state, f32::NAN, false, None, false);
        for v in u
            .params0
            .iter()
            .chain(u.params1.iter())
            .chain(u.params2.iter())
            .chain(u.params3.iter())
        {
            assert!(v.is_finite());
        }
        assert_eq!(u.params0[0], 0.0);
        assert_eq!(u.params0[2], -4.0);
        assert_eq!(u.params0[3], 4.0);
        assert_eq!(u.params2[3], 0.0);
    }
}
