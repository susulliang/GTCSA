use super::*;

use super::tests::{document, frontage, section};
use super::*;

/// A flat pavement / road plate so the eye-height frame has a ground plane.
fn plate(
    origin: Vec3,
    along: Vec3,
    out: Vec3,
    along_m: f32,
    out_m: f32,
    rise: f32,
    surface: ShopSurface,
) -> ShopBatch {
    let far = Vec3::Y * rise;
    let corners = [
        origin,
        origin + along * along_m + far,
        origin + along * along_m + out * out_m + far,
        origin + out * out_m,
    ];
    let metres = [
        Vec2::new(0.0, 0.0),
        Vec2::new(along_m, 0.0),
        Vec2::new(along_m, out_m),
        Vec2::new(0.0, out_m),
    ];
    let uvs = metres.map(|value| tiled_uv(surface, value));
    let mut mesh = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    for (index, corner) in corners.iter().enumerate() {
        mesh.verts.push(engine_render::mesh::Vertex {
            pos: [corner.x, corner.y, corner.z],
            normal: [0.0, 1.0, 0.0],
            uv: [uvs[index].x, uvs[index].y],
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
    }
    mesh.indices = vec![0, 3, 2, 0, 2, 1];
    ShopBatch {
        chunk: [0, 0],
        surface,
        mesh,
    }
}

/// Writes the eye-height shop-row frames a host with no GPU can still review.
/// A no-op unless `GTCSA_CQ_SHOP_CAPTURE=1`, so the normal suite stays clean.
#[test]
fn eye_height_captures() {
    if std::env::var("GTCSA_CQ_SHOP_CAPTURE").is_err() {
        eprintln!("cq_shopfronts capture: skipped (set GTCSA_CQ_SHOP_CAPTURE=1)");
        return;
    }
    use std::path::{Path, PathBuf};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out_dir = root.join("captures/v0212-shops");
    std::fs::create_dir_all(&out_dir).expect("capture dir");
    let atlas_path = root.join("assets/textures/cq_shops/atlas.png");
    let atlas = image::open(&atlas_path)
        .expect("shop atlas missing; run tools/build_cq_shop_atlas.py")
        .to_rgba8();

    let fixture = StreetDocument::fixture().expect("fixture validates");
    let fixture_plan = plan_shopfronts(&fixture, &ShopOptions::default());

    let mut sloped = document(
        vec![section(
            "s:slope",
            None,
            None,
            0,
            vec![
                [600.0, 240.0, 0.0],
                [600.0, 240.5, 12.0],
                [600.0, 241.0, 24.0],
            ],
            Some(7.0),
        )],
        vec![frontage(
            "lot:slope",
            "s:slope",
            Side::Right,
            0.0,
            24.0,
            240.55,
        )],
        Vec::new(),
    );
    sloped.frontages[0].clear_zone_m = 1.8;
    let slope_plan = plan_shopfronts(&sloped, &ShopOptions::default());

    let corner = document(
        vec![
            section(
                "s:a",
                None,
                Some("n:corner"),
                0,
                vec![[700.0, 240.0, 0.0], [700.0, 240.0, 10.0]],
                Some(7.0),
            ),
            section(
                "s:b",
                Some("n:corner"),
                None,
                0,
                vec![[700.0, 240.0, 10.0], [710.0, 240.0, 10.0]],
                Some(7.0),
            ),
        ],
        vec![
            frontage("lot:a-corner", "s:a", Side::Right, 2.0, 10.0, 240.02),
            frontage("lot:b-corner", "s:b", Side::Right, 0.0, 8.0, 240.02),
        ],
        Vec::new(),
    );
    let corner_plan = plan_shopfronts(&corner, &ShopOptions::default());

    struct Shot {
        name: &'static str,
        plan: ShopfrontPlan,
        plate: ShopBatch,
        camera: preview::Camera,
        note: &'static str,
    }
    let eye = preview::EYE_HEIGHT_M;
    let fixture_section = fixture.section("cz:zh:main-s").expect("section");
    let fixture_start = front_point(fixture_section, Side::Right, 18.0).expect("front");
    let fixture_n = outward_normal(fixture_section, Side::Right, 18.0).expect("normal");
    let fixture_u = horizontal_tangent(fixture_section, 18.0).expect("tangent");
    let fixture_rise = deck_y(fixture_section, 43.0).expect("deck") - fixture_start.y;
    let slope_section = sloped.section("s:slope").expect("section");
    let slope_start = front_point(slope_section, Side::Right, 0.0).expect("front");
    let slope_n = outward_normal(slope_section, Side::Right, 6.0).expect("normal");
    let slope_u = horizontal_tangent(slope_section, 0.0).expect("tangent");
    let slope_rise = deck_y(slope_section, 24.0).expect("deck") - slope_start.y;

    let shots = vec![
        Shot {
            name: "eye-row-fixture",
            plan: fixture_plan,
            plate: plate(
                fixture_start - fixture_u * 25.0 - fixture_n * 0.4,
                fixture_u,
                fixture_n,
                220.0,
                200.0,
                fixture_rise * 220.0 / 25.0,
                ShopSurface::THRESHOLD,
            ),
            camera: preview::Camera {
                eye: fixture_start + fixture_u * 5.6 + fixture_n * 7.4 + Vec3::Y * eye,
                target: fixture_start + fixture_u * 6.2 + Vec3::Y * (eye - 0.18),
                fov_y_deg: 52.0,
            },
            note: "contract fixture row on cz:zh:main-s, three bays and the 渝都书局 board",
        },
        Shot {
            name: "eye-row-slope",
            plan: slope_plan,
            plate: plate(
                slope_start - slope_u * 25.0 - slope_n * 0.4,
                slope_u,
                slope_n,
                220.0,
                200.0,
                slope_rise * 220.0 / 24.0,
                ShopSurface::THRESHOLD,
            ),
            camera: preview::Camera {
                eye: slope_start + slope_n * 6.8 + slope_u * (-0.5) + Vec3::Y * eye,
                target: slope_start + slope_u * 10.0 + Vec3::Y * (eye - 0.12),
                fov_y_deg: 54.0,
            },
            note: "4.2% uphill row: stepped plinths to the real thresholds",
        },
        Shot {
            name: "eye-corner",
            plan: corner_plan,
            plate: plate(
                Vec3::new(600.0, 240.0, -80.0),
                Vec3::X,
                Vec3::Z,
                200.0,
                200.0,
                0.0,
                ShopSurface::THRESHOLD,
            ),
            camera: preview::Camera {
                eye: Vec3::new(699.6, 240.0 + eye, 12.4),
                target: Vec3::new(703.4, 241.15, 6.5),
                fov_y_deg: 58.0,
            },
            note: "L corner: one lot owns the return, the neighbour's board stops short",
        },
    ];

    let mut entries = Vec::new();
    for shot in shots {
        let mut batches = shot.plan.batches.clone();
        batches.push(shot.plate);
        let (image, tris) = preview::render(&batches, &shot.camera, 1280, 720, &atlas, 2);
        let path: PathBuf = out_dir.join(format!("{}.png", shot.name));
        image.save(&path).expect("write capture");
        let bytes = std::fs::read(&path).expect("read capture");
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let hex: String = digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        entries.push(format!(
            "    {{\"name\": \"{}\", \"png\": \"{}\", \"sha256\": \"{}\", \"bytes\": {}, \
                 \"resolution\": [1280, 720], \"supersample\": 2, \"triangles\": {}, \
                 \"eye_m\": [{:.3}, {:.3}, {:.3}], \"look_at_m\": [{:.3}, {:.3}, {:.3}], \
                 \"fov_y_deg\": {:.1}, \"note\": \"{}\"}}",
            shot.name,
            path.file_name().unwrap().to_string_lossy(),
            hex,
            bytes.len(),
            tris,
            shot.camera.eye.x,
            shot.camera.eye.y,
            shot.camera.eye.z,
            shot.camera.target.x,
            shot.camera.target.y,
            shot.camera.target.z,
            shot.camera.fov_y_deg,
            shot.note
        ));
        println!("wrote {} ({} tris, {})", path.display(), tris, hex);
    }
    let manifest = format!(
        "{{\n  \"schema\": 1,\n  \"doc\": \"v0212_shopfront_eye_height\",\n  \
             \"renderer\": \"src/city_chunks/cq_shopfronts.rs::preview (CPU raster, no GPU)\",\n  \
             \"atlas\": \"assets/textures/cq_shops/atlas.png\",\n  \
             \"atlas_sha256\": \"{}\",\n  \
             \"limit\": \"CPU software capture: layout, geometry and atlas only; not a GPU visual-parity verdict.\",\n  \
             \"frames\": [\n{}\n  ]\n}}\n",
        {
            let bytes = std::fs::read(&atlas_path).expect("atlas");
            let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
            digest
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        },
        entries.join(",\n")
    );
    std::fs::write(out_dir.join("capture_manifest.json"), manifest).expect("manifest");
    println!(
        "capture manifest: {}",
        out_dir.join("capture_manifest.json").display()
    );
}
