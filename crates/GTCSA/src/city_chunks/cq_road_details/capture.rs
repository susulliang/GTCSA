use super::*;

use std::path::{Path, PathBuf};

use glam::Vec3;

use super::*;

const W: u32 = 960;
const H: u32 = 540;

pub(super) struct Tri {
    pub(super) p: [Vec3; 3],
    pub(super) colour: Vec3,
    pub(super) emissive: f32,
}

fn quad(tris: &mut Vec<Tri>, a: Vec3, b: Vec3, c: Vec3, d: Vec3, colour: Vec3, emissive: f32) {
    tris.push(Tri {
        p: [a, b, c],
        colour,
        emissive,
    });
    tris.push(Tri {
        p: [a, c, d],
        colour,
        emissive,
    });
}

fn cuboid(tris: &mut Vec<Tri>, centre: Vec3, size: Vec3, colour: Vec3) {
    let h = size * 0.5;
    let (x, y, z) = (Vec3::X * h.x, Vec3::Y * h.y, Vec3::Z * h.z);
    let p = |sx: f32, sy: f32, sz: f32| centre + x * sx + y * sy + z * sz;
    quad(
        tris,
        p(-1.0, 1.0, -1.0),
        p(1.0, 1.0, -1.0),
        p(1.0, 1.0, 1.0),
        p(-1.0, 1.0, 1.0),
        colour,
        0.0,
    );
    quad(
        tris,
        p(-1.0, -1.0, 1.0),
        p(1.0, -1.0, 1.0),
        p(1.0, -1.0, -1.0),
        p(-1.0, -1.0, -1.0),
        colour,
        0.0,
    );
    quad(
        tris,
        p(-1.0, -1.0, -1.0),
        p(1.0, -1.0, -1.0),
        p(1.0, 1.0, -1.0),
        p(-1.0, 1.0, -1.0),
        colour,
        0.0,
    );
    quad(
        tris,
        p(1.0, -1.0, 1.0),
        p(-1.0, -1.0, 1.0),
        p(-1.0, 1.0, 1.0),
        p(1.0, 1.0, 1.0),
        colour,
        0.0,
    );
    quad(
        tris,
        p(-1.0, -1.0, 1.0),
        p(-1.0, -1.0, -1.0),
        p(-1.0, 1.0, -1.0),
        p(-1.0, 1.0, 1.0),
        colour,
        0.0,
    );
    quad(
        tris,
        p(1.0, -1.0, -1.0),
        p(1.0, -1.0, 1.0),
        p(1.0, 1.0, 1.0),
        p(1.0, 1.0, -1.0),
        colour,
        0.0,
    );
}

/// Capture-only stand-in for R's carriageway.  Not shipped geometry: it only
/// gives the paint something to lie on, using the same station samples.
pub(super) fn deck_triangles(document: &StreetDocument, focus: Vec3, radius: f32) -> Vec<Tri> {
    let mut tris = Vec::new();
    let asphalt = Vec3::new(0.14, 0.14, 0.15);
    for section in &document.sections {
        let half = section.width_m.unwrap_or(6.0) * 0.5;
        let stations = section.stations();
        let (Some(first), Some(last)) = (stations.first().copied(), stations.last().copied())
        else {
            continue;
        };
        let mut station = first;
        while station < last - 1e-3 {
            let next = (station + 3.0).min(last);
            let (Ok(a), Ok(b)) = (section.sample(station), section.sample(next)) else {
                station = next;
                continue;
            };
            let a_pos = Vec3::from(a.xyz);
            if a_pos.distance(focus) > radius {
                station = next;
                continue;
            }
            let a_side_unit = Vec3::from(a.side);
            let b_side_unit = Vec3::from(b.side);
            let a_side = a_side_unit * half;
            let b_side = b_side_unit * half;
            let b_pos = Vec3::from(b.xyz);
            quad(
                &mut tris,
                a_pos + a_side,
                a_pos - a_side,
                b_pos - b_side,
                b_pos + b_side,
                asphalt,
                0.0,
            );
            // Kerb-high footway either side, so the deck reads as a street
            // and its edge is never a floating slab.
            let kerb = 0.14;
            let footway = 2.2;
            let paving = Vec3::new(0.33, 0.33, 0.34);
            for side in [-1.0f32, 1.0] {
                let inner_a = a_pos + a_side_unit * half * side + Vec3::Y * kerb;
                let outer_a = a_pos + a_side_unit * (half + footway) * side + Vec3::Y * kerb;
                let inner_b = b_pos + b_side_unit * half * side + Vec3::Y * kerb;
                let outer_b = b_pos + b_side_unit * (half + footway) * side + Vec3::Y * kerb;
                quad(&mut tris, inner_a, outer_a, outer_b, inner_b, paving, 0.0);
                let drop = Vec3::Y * 2.5;
                let fill = Vec3::new(0.20, 0.20, 0.21);
                quad(
                    &mut tris,
                    outer_a,
                    outer_a - drop,
                    outer_b - drop,
                    outer_b,
                    fill,
                    0.0,
                );
            }
            station = next;
        }
    }
    tris
}

pub(super) fn paint_triangles(details: &RoadDetails) -> Vec<Tri> {
    let mut tris = Vec::new();
    for batch in &details.paint.batches {
        let colour = Vec3::from(batch.material.rgb);
        for index in batch.mesh.indices.chunks(3) {
            if index.len() < 3 {
                continue;
            }
            let point = |i: u32| Vec3::from(batch.mesh.verts[i as usize].pos);
            tris.push(Tri {
                p: [point(index[0]), point(index[1]), point(index[2])],
                colour,
                emissive: 0.0,
            });
        }
    }
    tris
}

pub(super) fn head_triangles(views: &[HeadView]) -> Vec<Tri> {
    let mut tris = Vec::new();
    let pole = Vec3::new(0.26, 0.27, 0.28);
    let housing = Vec3::new(0.045, 0.045, 0.05);
    for view in views {
        let base = Vec3::from(view.position);
        let facing = Vec3::from(view.facing).normalize_or_zero();
        let right = Vec3::Y.cross(facing).normalize_or_zero();
        if view.kind == HeadKind::Vehicle {
            cuboid(
                &mut tris,
                base + Vec3::Y * 1.6,
                Vec3::new(0.12, 3.2, 0.12),
                pole,
            );
            cuboid(
                &mut tris,
                base + Vec3::Y * 2.6,
                Vec3::new(0.40, 1.05, 0.32),
                housing,
            );
            for (aspect, height, colour) in [
                (Aspect::Red, 2.95f32, Vec3::new(1.0, 0.10, 0.06)),
                (Aspect::Amber, 2.60, Vec3::new(1.0, 0.58, 0.06)),
                (Aspect::Green, 2.25, Vec3::new(0.10, 1.0, 0.32)),
            ] {
                let active = view.aspect == Some(aspect);
                let colour = if active { colour } else { colour * 0.22 };
                let centre = base + Vec3::Y * height + facing * 0.17;
                let size = 0.14;
                quad(
                    &mut tris,
                    centre - right * size - Vec3::Y * size,
                    centre + right * size - Vec3::Y * size,
                    centre + right * size + Vec3::Y * size,
                    centre - right * size + Vec3::Y * size,
                    colour,
                    if active { 1.8 } else { 0.01 },
                );
            }
        } else {
            cuboid(
                &mut tris,
                base + Vec3::Y * 1.25,
                Vec3::new(0.10, 2.5, 0.10),
                pole,
            );
            cuboid(
                &mut tris,
                base + Vec3::Y * 2.45,
                Vec3::new(0.30, 0.60, 0.26),
                housing,
            );
            let walk = view.pedestrian == Some(PedAspect::Walk);
            let colour = if walk {
                Vec3::new(0.10, 1.0, 0.32)
            } else {
                Vec3::new(1.0, 0.12, 0.06)
            };
            let centre = base + Vec3::Y * 2.45 + facing * 0.16;
            quad(
                &mut tris,
                centre - right * 0.09 - Vec3::Y * 0.09,
                centre + right * 0.09 - Vec3::Y * 0.09,
                centre + right * 0.09 + Vec3::Y * 0.09,
                centre - right * 0.09 + Vec3::Y * 0.09,
                colour,
                1.8,
            );
        }
    }
    tris
}

fn render(tris: &[Tri], eye: Vec3, target: Vec3, day: bool) -> Vec<u8> {
    let view = glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
    let proj = glam::camera::rh::proj::directx::perspective(
        58f32.to_radians(),
        W as f32 / H as f32,
        0.08,
        900.0,
    );
    let clip_from_world = proj * view;
    let mut depth = vec![f32::INFINITY; (W * H) as usize];
    let mut pixels = vec![0u8; (W * H * 4) as usize];
    let (sky_top, sky_bottom) = if day {
        (Vec3::new(0.52, 0.62, 0.76), Vec3::new(0.78, 0.80, 0.81))
    } else {
        (
            Vec3::new(0.008, 0.012, 0.030),
            Vec3::new(0.045, 0.045, 0.075),
        )
    };
    for y in 0..H {
        let t = y as f32 / H as f32;
        let c = sky_top.lerp(sky_bottom, t);
        for x in 0..W {
            let i = ((y * W + x) * 4) as usize;
            pixels[i] = (c.x.clamp(0.0, 1.0) * 255.0) as u8;
            pixels[i + 1] = (c.y.clamp(0.0, 1.0) * 255.0) as u8;
            pixels[i + 2] = (c.z.clamp(0.0, 1.0) * 255.0) as u8;
            pixels[i + 3] = 255;
        }
    }
    let sun = if day {
        Vec3::new(0.38, 0.86, 0.34).normalize()
    } else {
        Vec3::new(-0.30, 0.62, 0.42).normalize()
    };
    for tri in tris {
        // Clip against the near plane in homogeneous space so a deck quad
        // straddling the camera plane is trimmed, not dropped.
        let mut polygon: Vec<[f32; 4]> = tri
            .p
            .iter()
            .map(|point| {
                let clip = clip_from_world * point.extend(1.0);
                [clip.x, clip.y, clip.z, clip.w]
            })
            .collect();
        let mut clipped: Vec<[f32; 4]> = Vec::new();
        for index in 0..polygon.len() {
            let current = polygon[index];
            let next = polygon[(index + 1) % polygon.len()];
            let current_in = current[3] >= 0.05;
            let next_in = next[3] >= 0.05;
            if current_in {
                clipped.push(current);
            }
            if current_in != next_in {
                let t = (0.05 - current[3]) / (next[3] - current[3]);
                clipped.push([
                    current[0] + (next[0] - current[0]) * t,
                    current[1] + (next[1] - current[1]) * t,
                    current[2] + (next[2] - current[2]) * t,
                    0.05,
                ]);
            }
        }
        if clipped.len() < 3 {
            continue;
        }
        polygon = clipped;
        let mut normal = (tri.p[1] - tri.p[0])
            .cross(tri.p[2] - tri.p[0])
            .normalize_or_zero();
        if normal.y < 0.0 {
            normal = -normal;
        }
        let light = if day {
            0.34 + 0.80 * normal.dot(sun).max(0.0)
        } else {
            0.20 + 0.12 * normal.dot(sun).max(0.0)
        };
        let mut rgb = tri.colour * light + tri.colour * tri.emissive;
        // Distance haze: keeps far fixture fragments from reading as
        // floating ribbons against the sky.
        let centroid = (tri.p[0] + tri.p[1] + tri.p[2]) / 3.0;
        let haze = ((centroid.distance(eye) - 45.0) / 80.0).clamp(0.0, 0.85);
        rgb = rgb.lerp(sky_bottom, haze * if day { 1.0 } else { 0.7 });
        for corner in 1..polygon.len() - 1 {
            let triangle = [polygon[0], polygon[corner], polygon[corner + 1]];
            let mut screen = [(0.0f32, 0.0f32, 0.0f32); 3];
            for (index, clip) in triangle.iter().enumerate() {
                screen[index] = (
                    (clip[0] / clip[3] * 0.5 + 0.5) * W as f32,
                    (0.5 - clip[1] / clip[3] * 0.5) * H as f32,
                    clip[2] / clip[3],
                );
            }
            let (a, b, c) = (screen[0], screen[1], screen[2]);
            let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            if area.abs() < 1e-5 {
                continue;
            }
            let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
            let max_x = a.0.max(b.0).max(c.0).ceil().min(W as f32 - 1.0) as i32;
            let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
            let max_y = a.1.max(b.1).max(c.1).ceil().min(H as f32 - 1.0) as i32;
            for py in min_y..=max_y {
                for px in min_x..=max_x {
                    let p = (px as f32 + 0.5, py as f32 + 0.5);
                    let w0 = ((b.0 - p.0) * (c.1 - p.1) - (b.1 - p.1) * (c.0 - p.0)) / area;
                    let w1 = ((c.0 - p.0) * (a.1 - p.1) - (c.1 - p.1) * (a.0 - p.0)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                        continue;
                    }
                    let z = a.2 * w0 + b.2 * w1 + c.2 * w2;
                    let index = (py * W as i32 + px) as usize;
                    if z >= depth[index] {
                        continue;
                    }
                    depth[index] = z;
                    let i = index * 4;
                    pixels[i] = (rgb.x.clamp(0.0, 1.0) * 255.0) as u8;
                    pixels[i + 1] = (rgb.y.clamp(0.0, 1.0) * 255.0) as u8;
                    pixels[i + 2] = (rgb.z.clamp(0.0, 1.0) * 255.0) as u8;
                    pixels[i + 3] = 255;
                }
            }
        }
    }
    pixels
}

fn mean_luma(pixels: &[u8]) -> f32 {
    let mut sum = 0.0f64;
    let mut count = 0.0f64;
    for pixel in pixels.chunks(4) {
        sum += 0.2126 * pixel[0] as f64 + 0.7152 * pixel[1] as f64 + 0.0722 * pixel[2] as f64;
        count += 1.0;
    }
    (sum / count.max(1.0) / 255.0) as f32
}

fn capture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../captures/v0212/paint")
}

fn write_png(path: &Path, pixels: &[u8]) {
    image::save_buffer(path, pixels, W, H, image::ColorType::Rgba8)
        .unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

#[test]
fn captures_day_and_night_from_driver_and_pedestrian_height() {
    let document = StreetDocument::fixture().expect("fixture");
    let config = RoadDetailConfig::default();
    let design = config.design.clone();
    let details = compile_cq_road_details(&document, &config);
    let views = details.signals.head_views(1.0);
    assert!(views.iter().any(|view| view.kind == HeadKind::Vehicle));

    let focus = Vec3::new(500.0, 220.0, 660.0);
    let mut tris = deck_triangles(&document, focus, 140.0);
    let deck_count = tris.len();
    tris.extend(paint_triangles(&details));
    let paint_count = tris.len() - deck_count;
    tris.extend(head_triangles(&views));
    assert!(deck_count > 100, "capture deck is empty");
    assert!(paint_count > 100, "capture paint is empty");

    // Driver eye 1.35 m over the deck, looking north at the junction; the
    // pedestrian stands on the near kerb 1.7 m up, looking across the zebra.
    let poses = [
        (
            "day-driver",
            Vec3::new(500.0, 220.55, 630.0),
            Vec3::new(500.0, 220.10, 662.0),
            true,
        ),
        (
            "day-pedestrian",
            Vec3::new(495.0, 221.42, 644.5),
            Vec3::new(505.0, 219.95, 651.5),
            true,
        ),
        (
            "night-driver",
            Vec3::new(500.0, 220.55, 630.0),
            Vec3::new(500.0, 220.10, 662.0),
            false,
        ),
        (
            "night-pedestrian",
            Vec3::new(495.0, 221.42, 644.5),
            Vec3::new(505.0, 219.95, 651.5),
            false,
        ),
    ];

    let dir = capture_dir();
    std::fs::create_dir_all(&dir).expect("create capture directory");
    let mut records = Vec::new();
    let mut lumas: Vec<(&str, f32)> = Vec::new();
    for (name, eye, target, day) in poses {
        let pixels = render(&tris, eye, target, day);
        let path = dir.join(format!("{name}.png"));
        write_png(&path, &pixels);
        let bytes = std::fs::read(&path).expect("read back capture");
        let luma = mean_luma(&pixels);
        records.push(serde_json::json!({
            "name": name,
            "file": format!("{name}.png"),
            "sha256": sha256_hex(&bytes),
            "eye_m": [eye.x, eye.y, eye.z],
            "target_m": [target.x, target.y, target.z],
            "daylight": day,
            "mean_luma": luma,
        }));
        lumas.push((name, luma));
    }
    let day_driver = lumas
        .iter()
        .find(|(name, _)| *name == "day-driver")
        .unwrap()
        .1;
    let night_driver = lumas
        .iter()
        .find(|(name, _)| *name == "night-driver")
        .unwrap()
        .1;
    let day_ped = lumas
        .iter()
        .find(|(name, _)| *name == "day-pedestrian")
        .unwrap()
        .1;
    let night_ped = lumas
        .iter()
        .find(|(name, _)| *name == "night-pedestrian")
        .unwrap()
        .1;
    assert!(
        day_driver > night_driver * 1.6,
        "day {day_driver} and night {night_driver} are not distinct"
    );
    assert!(day_ped > night_ped * 1.6);
    assert!(day_driver > 0.15, "the daylight capture is nearly black");

    let manifest = serde_json::json!({
        "tag": "v0.2.12-t-paint",
        "fixture": "assets/maps/chongqing_cbd/streets_v012_fixture.json",
        "fixture_sha256": StreetDocument::fixture_sha256(),
        "paint_manifest_sha256": PaintManifest::sha256(),
        "paint_digest": details.digest(),
        "producer_version": CQ_ROAD_DETAILS_VERSION,
        "renderer": "software raster (no Vulkan ICD in this sandbox); layout evidence, not GPU parity",
        "resolution": [W, H],
        "design_values": {
            "stroke_m": design.stroke_m,
            "dash_m": design.dash_m,
            "gap_m": design.gap_m,
            "zebra_bar_m": design.zebra_bar_m,
            "arrow_length_m": design.arrow_length_m,
            "deck_lift_m": design.deck_lift_m,
            "note": "design values, not surveyed facts"
        },
        "stats": {
            "strokes": details.paint.stats.strokes,
            "yellow": details.paint.stats.yellow_strokes,
            "white": details.paint.stats.white_strokes,
            "zebra": details.paint.stats.zebra_strokes,
            "arrows": details.paint.stats.arrows,
            "junction_cap_clips": details.paint.stats.junction_cap_clips,
            "keep_out_clips": details.paint.stats.keep_out_clips,
        },
        "signal": details.signals.plans.first().map(|plan| serde_json::json!({
            "junction": plan.junction_id,
            "evidence": plan.evidence.as_str(),
            "cycle_s": plan.cycle_s,
            "phases": plan.phases.iter().map(|phase| phase.label()).collect::<Vec<_>>(),
            "heads": plan.heads.len(),
        })),
        "shots": records,
    });
    let manifest_path = dir.join("capture_manifest.json");
    std::fs::write(
        &manifest_path,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&manifest).expect("manifest serializes")
        ),
    )
    .expect("write capture manifest");
}
