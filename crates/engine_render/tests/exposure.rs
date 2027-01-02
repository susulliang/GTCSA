//! Workstream I acceptance test: masked sign emission.
//!
//! The reference camera is the market approach from the art guide
//! (`roadmaps/cyber-hong-kong-art-overhaul.md` §3/§4A): eye at
//! `(-62, 1.8, -12)` looking toward the market curve at `(-50, 1.1, -14.8)`.
//! Because this sandbox has no authored HK content loaded, the geometry under that
//! pose is a proxy street (wet ground with a gutter/cover mask, a sign panel with
//! lettering mask and a receiver ledge) — the camera numbers, exposure lock and
//! comparison method are the ones the gate specifies.
//!
//! Every pair is rendered after the same warm-up so the amortised GI probe grid has
//! converged; otherwise two "identical" frames legitimately differ while the probes
//! rotate. Captures are written to `captures/v024-exposure/`. They are lavapipe
//! evidence for layout and gross colour, not a substitute for the Intel release run.

use std::path::{Path, PathBuf};

use engine_render::{
    CameraParams, CpuMesh, DrawCmd, FrameFx, FrameParams, GpuMesh, LocalLightGpu, PbrMaterial,
    QualityPreset, RenderContext, Renderer, Vertex, WeatherMode,
};
use glam::{Mat4, Vec3, Vec4};

const CAPTURE_W: u32 = 960;
const CAPTURE_H: u32 = 540;
/// Fixed simulation time so dry/rain captures share the same ripple phase.
const FRAME_TIME: f32 = 12.0;
/// Exposure is pinned for every comparison in this file.
const EXPOSURE: f32 = 1.0;
/// Frames needed for the amortised GI probe cursor to cover the grid twice.
const WARMUP_FRAMES: usize = 26;

fn software_context() -> Option<(wgpu::Instance, RenderContext)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: true,
        apply_limit_buckets: false,
    }))
    .ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("exposure_test_device"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        default_queue: wgpu::QueueDescriptor {
            label: Some("exposure_test_queue"),
        },
    }))
    .ok()?;
    let ctx = RenderContext::new_headless(
        device,
        queue,
        wgpu::TextureFormat::Rgba8Unorm,
        (CAPTURE_W, CAPTURE_H),
    );
    Some((instance, ctx))
}

fn reference_camera() -> CameraParams {
    let pos = Vec3::new(-62.0, 1.8, -12.0);
    let target = Vec3::new(-50.0, 1.1, -14.8);
    let view = glam::camera::rh::view::look_at_mat4(pos, target, Vec3::Y);
    let proj = glam::camera::rh::proj::directx::perspective(
        58f32.to_radians(),
        CAPTURE_W as f32 / CAPTURE_H as f32,
        0.1,
        300.0,
    );
    CameraParams { pos, view, proj }
}

/// Close-up on the sign and its receiver ledge: the emission gate needs the glyphs
/// larger than the bloom kernel to be measurable at 960x540.
fn sign_camera() -> CameraParams {
    let pos = Vec3::new(-57.2, 2.9, -13.2);
    let target = Vec3::new(-52.2, 2.75, -13.3);
    let view = glam::camera::rh::view::look_at_mat4(pos, target, Vec3::Y);
    let proj = glam::camera::rh::proj::directx::perspective(
        58f32.to_radians(),
        CAPTURE_W as f32 / CAPTURE_H as f32,
        0.1,
        300.0,
    );
    CameraParams { pos, view, proj }
}

fn capture_path(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../captures/v024-exposure");
    std::fs::create_dir_all(&dir).expect("create capture dir");
    dir.join(name)
}

fn frame_params() -> FrameParams {
    FrameParams {
        time: FRAME_TIME,
        dt: 1.0 / 60.0,
        flash_alpha: 0.0,
        damage_vignette: 0.0,
        indoor_factor: 0.0,
        bullet_time: 0.0,
        player_shadow: None,
        fx: FrameFx::default(),
    }
}

// ---------------------------------------------------------------- geometry ----

fn vertex(pos: Vec3, normal: Vec3, uv: (f32, f32), tangent: Vec3) -> Vertex {
    Vertex {
        pos: pos.to_array(),
        normal: normal.to_array(),
        uv: [uv.0, uv.1],
        tangent: Vec4::new(tangent.x, tangent.y, tangent.z, 1.0).to_array(),
    }
}

/// Ground quad in XZ with UV = world mapping used by the mask generator.
fn ground_mesh() -> CpuMesh {
    let (x0, x1, z0, z1) = (-70.0f32, -48.0f32, -24.0f32, -2.0f32);
    let p = |x: f32, z: f32| Vec3::new(x, 0.0, z);
    let uv = |x: f32, z: f32| ((x - x0) / (x1 - x0), (z - z0) / (z1 - z0));
    let verts = vec![
        vertex(p(x0, z0), Vec3::Y, uv(x0, z0), Vec3::X),
        vertex(p(x1, z0), Vec3::Y, uv(x1, z0), Vec3::X),
        vertex(p(x1, z1), Vec3::Y, uv(x1, z1), Vec3::X),
        vertex(p(x0, z1), Vec3::Y, uv(x0, z1), Vec3::X),
    ];
    CpuMesh {
        verts,
        // CCW seen from +Y so the default back-face culling keeps the ground.
        indices: vec![0, 3, 2, 0, 2, 1],
    }
}

/// Vertical panel facing -X (toward the reference camera).
fn sign_mesh(center: Vec3, width: f32, height: f32) -> CpuMesh {
    let right = Vec3::Z;
    let up = Vec3::Y;
    let normal = -Vec3::X;
    let hl = right * (width * 0.5);
    let hh = up * (height * 0.5);
    let verts = vec![
        vertex(center - hl - hh, normal, (0.0, 1.0), right),
        vertex(center + hl - hh, normal, (1.0, 1.0), right),
        vertex(center + hl + hh, normal, (1.0, 0.0), right),
        vertex(center - hl + hh, normal, (0.0, 0.0), right),
    ];
    CpuMesh {
        verts,
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

// ----------------------------------------------------------------- textures ----

type Rgba = (u32, u32, Vec<u8>);

fn ground_albedo() -> Rgba {
    let size = 64u32;
    let mut data = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            let n = ((x * 7 + y * 13) % 11) as i32 - 5;
            let v = (42 + n).clamp(0, 255) as u8;
            data[i..i + 4].copy_from_slice(&[v, v.wrapping_add(1), v.wrapping_add(3), 255]);
        }
    }
    (size, size, data)
}

fn ground_arm() -> Rgba {
    (1, 1, vec![255, 220, 0, 255])
}

/// Gutter/basin on the far half of the street plus a sheltered strip under the
/// sign. `basin`/`cover` let the tests build control masks that differ in exactly
/// one channel, which isolates pooling from the weather's global haze change.
fn ground_mask(basin: bool, cover: bool) -> Rgba {
    let size = 256u32;
    let (x0, x1) = (-70.0f32, -48.0f32);
    let mut data = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            let wx = x0 + u * (x1 - x0);
            let b = if basin {
                smoothstep(-57.5, -56.0, wx) * (1.0 - smoothstep(-50.0, -48.5, wx))
            } else {
                0.0
            };
            let c = if cover {
                smoothstep(-52.5, -51.0, wx)
            } else {
                0.0
            };
            let i = ((y * size + x) * 4) as usize;
            data[i] = (b * 255.0) as u8;
            data[i + 1] = (c * 255.0) as u8;
            data[i + 2] = 0;
            data[i + 3] = 255;
        }
    }
    (size, size, data)
}

fn letter_at(u: f32, v: f32) -> bool {
    let bar = (0.15..0.28).contains(&u) || (0.42..0.55).contains(&u) || (0.69..0.82).contains(&u);
    bar && (0.30..0.70).contains(&v)
}

fn sign_albedo() -> Rgba {
    let (w, h) = (256u32, 128u32);
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let i = ((y * w + x) * 4) as usize;
            // Dirty but visible sign housing: the mask has to keep this panel dark
            // while the lettering stays emissive.
            let c = if letter_at(u, v) { 240u8 } else { 70u8 };
            data[i..i + 4].copy_from_slice(&[c, c, c.saturating_add(4), 255]);
        }
    }
    (w, h, data)
}

fn sign_arm() -> Rgba {
    (1, 1, vec![255, 150, 0, 255])
}

fn sign_mask() -> Rgba {
    let (w, h) = (256u32, 128u32);
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let i = ((y * w + x) * 4) as usize;
            // R basin / G cover are irrelevant on a sign; B is the lettering mask.
            data[i + 2] = if letter_at(u, v) { 255 } else { 0 };
            data[i + 3] = 255;
        }
    }
    (w, h, data)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// -------------------------------------------------------------------- scene ----

/// Material ids for each variant, so one renderer can draw several masks.
/// Some variants are kept for before/after comparisons even when a single
/// test does not read every field.
#[allow(dead_code)]
struct Scene {
    ground_masked: usize,
    ground_no_basin: usize,
    ground_no_cover: usize,
    ground_legacy: usize,
    sign_masked: usize,
    sign_legacy: usize,
    receiver: usize,
    ground_mesh: usize,
    sign_mesh: usize,
    receiver_mesh: usize,
}

fn build_scene(renderer: &mut Renderer) -> Scene {
    let device = renderer.ctx.device.clone();
    let queue = renderer.ctx.queue.clone();
    let layout = renderer.mat_layout.clone();

    let ground_mesh = renderer.add_mesh(GpuMesh::from_cpu(&device, "i_ground", &ground_mesh()));
    let sign_center = Vec3::new(-52.0, 3.4, -13.2);
    let sign_mesh = renderer.add_mesh(GpuMesh::from_cpu(
        &device,
        "i_sign",
        &sign_mesh(sign_center, 3.2, 1.6),
    ));
    let receiver_cpu = GpuMesh::unit_box_cpu(glam::Vec2::ONE);
    let receiver_mesh = renderer.add_mesh(GpuMesh::from_cpu(&device, "i_receiver", &receiver_cpu));

    let (ga_w, ga_h, ga) = ground_albedo();
    let (gr_w, gr_h, gr) = ground_arm();
    let make_ground = |renderer: &mut Renderer, mask: Option<Rgba>| {
        let arm = Some((gr_w, gr_h, gr.as_slice()));
        let albedo = Some((ga_w, ga_h, ga.as_slice()));
        let mat = match mask {
            Some((mw, mh, m)) => PbrMaterial::from_rgba_images_masked(
                &device,
                &queue,
                &layout,
                albedo,
                None,
                arm,
                Some((mw, mh, m.as_slice())),
                Vec3::splat(0.16),
                0.88,
                0.0,
            ),
            None => PbrMaterial::from_rgba_images(
                &device,
                &queue,
                &layout,
                albedo,
                None,
                arm,
                Vec3::splat(0.16),
                0.88,
                0.0,
            ),
        };
        renderer.add_material(mat)
    };
    let ground_masked = make_ground(renderer, Some(ground_mask(true, true)));
    let ground_no_basin = make_ground(renderer, Some(ground_mask(false, true)));
    let ground_no_cover = make_ground(renderer, Some(ground_mask(true, false)));
    let ground_legacy = make_ground(renderer, None);

    let (sa_w, sa_h, sa) = sign_albedo();
    let (sm_w, sm_h, sm) = sign_mask();
    let (sr_w, sr_h, sr) = sign_arm();
    let sign_legacy = renderer.add_material(PbrMaterial::from_rgba_images(
        &device,
        &queue,
        &layout,
        Some((sa_w, sa_h, &sa)),
        None,
        Some((sr_w, sr_h, &sr)),
        Vec3::splat(0.1),
        0.6,
        0.0,
    ));
    let sign_masked = renderer.add_material(PbrMaterial::from_rgba_images_masked(
        &device,
        &queue,
        &layout,
        Some((sa_w, sa_h, &sa)),
        None,
        Some((sr_w, sr_h, &sr)),
        Some((sm_w, sm_h, &sm)),
        Vec3::splat(0.1),
        0.6,
        0.0,
    ));

    let receiver = renderer.add_material(PbrMaterial::from_rgba_images(
        &device,
        &queue,
        &layout,
        None,
        None,
        None,
        Vec3::new(0.45, 0.43, 0.40),
        0.8,
        0.0,
    ));

    Scene {
        ground_masked,
        ground_no_basin,
        ground_no_cover,
        ground_legacy,
        sign_masked,
        sign_legacy,
        receiver,
        ground_mesh,
        sign_mesh,
        receiver_mesh,
    }
}

fn draws(scene: &Scene, ground: usize, sign: usize, tint: Vec3) -> Vec<DrawCmd> {
    vec![
        DrawCmd {
            mesh_id: scene.ground_mesh,
            material_id: ground,
            model: Mat4::IDENTITY,
            tint: Vec3::ONE,
            snow_weight: 0.0,
            cast_shadow: true,
        },
        DrawCmd {
            mesh_id: scene.sign_mesh,
            material_id: sign,
            model: Mat4::IDENTITY,
            tint,
            snow_weight: 0.0,
            cast_shadow: true,
        },
        DrawCmd {
            mesh_id: scene.receiver_mesh,
            material_id: scene.receiver,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(0.6, 0.16, 1.4),
                glam::Quat::IDENTITY,
                Vec3::new(-51.6, 1.9, -13.2),
            ),
            tint: Vec3::ONE,
            snow_weight: 0.0,
            cast_shadow: true,
        },
    ]
}

fn spill_light(intensity: f32) -> LocalLightGpu {
    LocalLightGpu {
        pos_radius: [-51.0, 3.4, -13.2, 6.0],
        color_int: [1.0, 0.75, 0.4, intensity],
    }
}

fn set_weather(renderer: &mut Renderer, rain: bool) {
    renderer.weather.set_mode(if rain {
        WeatherMode::Monsoon
    } else {
        WeatherMode::Clear
    });
    if rain {
        renderer.weather.snow_intensity = 1.0;
    }
    // Rain particles would dominate pixel statistics; the surface response is the
    // subject here, so the particle draw is disabled for the comparison captures.
    renderer.weather.particle_fraction = 0.0;
}

fn render(
    renderer: &mut Renderer,
    scene: &Scene,
    rain: bool,
    lights: &[LocalLightGpu],
    path: &Path,
) {
    set_weather(renderer, rain);
    let cam = reference_camera();
    let draw_list = draws(
        scene,
        scene.ground_masked,
        scene.sign_masked,
        Vec3::splat(2.2),
    );
    renderer.capture_frame_png(&cam, &frame_params(), &[], lights, &draw_list, &[], path);
}

/// Converges the amortised GI probe cursor before any measured capture.
fn warm_up(renderer: &mut Renderer, scene: &Scene) {
    let path = capture_path("_warmup.png");
    let lights = [spill_light(8.0)];
    for _ in 0..WARMUP_FRAMES {
        render(renderer, scene, true, &lights, &path);
    }
    let _ = std::fs::remove_file(&path);
}

// ------------------------------------------------------------------- pixels ----

fn load(path: &Path) -> image::RgbaImage {
    image::open(path)
        .unwrap_or_else(|e| panic!("decode {}: {e}", path.display()))
        .to_rgba8()
}

fn project(cam: &CameraParams, p: Vec3) -> (i32, i32) {
    let clip = cam.proj * cam.view * p.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    (
        ((ndc.x * 0.5 + 0.5) * CAPTURE_W as f32).round() as i32,
        ((0.5 - ndc.y * 0.5) * CAPTURE_H as f32).round() as i32,
    )
}

/// Mean colour (0..1) of a square window centred on a world point.
fn sample(img: &image::RgbaImage, cam: &CameraParams, p: Vec3, radius: i32) -> Vec3 {
    let (cx, cy) = project(cam, p);
    let mut acc = Vec3::ZERO;
    let mut n: f32 = 0.0;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let x = cx + dx;
            let y = cy + dy;
            if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
                continue;
            }
            let px = img.get_pixel(x as u32, y as u32).0;
            acc += Vec3::new(px[0] as f32, px[1] as f32, px[2] as f32) / 255.0;
            n += 1.0;
        }
    }
    acc / n.max(1.0)
}

fn luma(c: Vec3) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

#[allow(dead_code)]
fn point_delta(a: &image::RgbaImage, b: &image::RgbaImage, cam: &CameraParams, p: Vec3) -> f32 {
    (luma(sample(a, cam, p, 5)) - luma(sample(b, cam, p, 5))).abs()
}

#[allow(dead_code)]
fn mean_abs_diff(a: &image::RgbaImage, b: &image::RgbaImage) -> f32 {
    let mut acc = 0.0;
    let mut n: f32 = 0.0;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        for c in 0..3 {
            acc += (pa.0[c] as f32 - pb.0[c] as f32).abs() / 255.0;
            n += 1.0;
        }
    }
    acc / n.max(1.0)
}

fn append_metric(log: &mut Vec<String>, name: &str, value: f32) {
    log.push(format!("{name} {value:.4}"));
    println!("[i] {name} {value:.4}");
}

// -------------------------------------------------------------------- tests ----

const P_LETTER: Vec3 = Vec3::new(-52.0, 3.4, -14.11);
/// Panel corner clear of the lettering and the bloom halo, used as the "dark
/// housing" sample for the emission gate.
const P_HOUSING: Vec3 = Vec3::new(-52.0, 4.07, -11.92);
const P_RECEIVER: Vec3 = Vec3::new(-51.6, 1.99, -13.2);

#[test]
fn masked_emission_keeps_the_sign_housing_dark_and_the_glyphs_legible() {
    let Some((_instance, ctx)) = software_context() else {
        eprintln!("skip masked_emission_keeps_the_sign_housing_dark: no software adapter");
        return;
    };
    let mut renderer = Renderer::new_with_quality(ctx, QualityPreset::Standard);
    renderer.set_exposure_lock(Some(EXPOSURE));
    // The emission gate is a night-street sign: at noon the sky alone keeps every
    // housing bright and the test would measure daylight, not the mask.
    renderer.weather.time_of_day = 21.2;
    let scene = build_scene(&mut renderer);
    warm_up(&mut renderer, &scene);
    let cam = sign_camera();
    let tint = Vec3::splat(2.2);
    let mut log = Vec::new();
    let capture_sign =
        |renderer: &mut Renderer, sign: usize, exposure: f32, light: f32, name: &str| {
            renderer.set_exposure_lock(Some(exposure));
            let path = capture_path(name);
            renderer.capture_frame_png(
                &cam,
                &frame_params(),
                &[],
                &[spill_light(light)],
                &draws(&scene, scene.ground_masked, sign, tint),
                &[],
                &path,
            );
            load(&path)
        };

    let masked = capture_sign(
        &mut renderer,
        scene.sign_masked,
        1.0,
        8.0,
        "sign_fixed_exposure.png",
    );
    let legacy = capture_sign(
        &mut renderer,
        scene.sign_legacy,
        1.0,
        8.0,
        "sign_fixed_exposure_legacy_mask_absent.png",
    );
    let no_spill = capture_sign(
        &mut renderer,
        scene.sign_masked,
        1.0,
        0.0,
        "sign_fixed_exposure_no_spill.png",
    );

    let letters = luma(sample(&masked, &cam, P_LETTER, 4));
    let housing = luma(sample(&masked, &cam, P_HOUSING, 4));
    let legacy_housing = luma(sample(&legacy, &cam, P_HOUSING, 4));
    let legacy_letters = luma(sample(&legacy, &cam, P_LETTER, 4));
    let receiver_on = luma(sample(&masked, &cam, P_RECEIVER, 4));
    let receiver_off = luma(sample(&no_spill, &cam, P_RECEIVER, 4));

    append_metric(&mut log, "sign_letter_luma", letters);
    append_metric(&mut log, "sign_housing_luma_masked", housing);
    append_metric(&mut log, "sign_housing_luma_legacy", legacy_housing);
    append_metric(
        &mut log,
        "sign_glyph_contrast_masked",
        letters / housing.max(0.001),
    );
    append_metric(
        &mut log,
        "sign_glyph_contrast_legacy",
        legacy_letters / legacy_housing.max(0.001),
    );
    append_metric(&mut log, "receiver_luma_spill_on", receiver_on);
    append_metric(&mut log, "receiver_luma_spill_off", receiver_off);

    assert!(
        letters > 0.45 && letters > housing * 2.2,
        "white lettering must stay legible at fixed exposure: {letters:.3} vs {housing:.3}"
    );
    assert!(
        housing < 0.5,
        "the sign housing must stay dark, got {housing:.3}"
    );
    assert!(
        legacy_housing > housing + 0.03,
        "without the emission mask the housing lights up: {legacy_housing:.3} vs {housing:.3}"
    );
    assert!(
        receiver_on > receiver_off + 0.01,
        "the bounded spill light must land on the receiver below the sign: {receiver_on:.3} vs {receiver_off:.3}"
    );

    // Exposure sweep with the exposure pinned per shot: the glyphs must not collapse
    // into the housing when the iris moves one stop either way.
    let mut ratios = Vec::new();
    for (exposure, name) in [
        (0.7f32, "sign_exposure_low.png"),
        (1.4f32, "sign_exposure_high.png"),
    ] {
        let img = capture_sign(&mut renderer, scene.sign_masked, exposure, 8.0, name);
        let l = luma(sample(&img, &cam, P_LETTER, 4));
        let h = luma(sample(&img, &cam, P_HOUSING, 4));
        append_metric(
            &mut log,
            &format!("sign_contrast_exposure_{exposure:.1}"),
            l / h.max(0.001),
        );
        ratios.push(l / h.max(0.001));
    }
    assert!(
        ratios.iter().all(|r| *r > 1.8),
        "glyph contrast must survive an exposure shift, got {ratios:?}"
    );

    std::fs::write(capture_path("metrics_sign.txt"), log.join("\n") + "\n")
        .expect("write sign metrics");
}
