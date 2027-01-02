use engine_render::mesh::CpuMesh;
use glam::{Vec2, Vec3};

use crate::city_chunks::cq_roads;
use crate::city_chunks::geography_cq;

use super::placement::{inside_lot, inside_pit};
use super::*;

fn mesh_checksum(mesh: &CpuMesh) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for vertex in &mesh.verts {
        for value in vertex.pos.iter().chain(vertex.normal.iter()) {
            hash ^= u64::from(value.to_bits());
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    for &index in &mesh.indices {
        hash ^= u64::from(index);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[test]
fn scatter_is_deterministic() {
    let first = build_scatter();
    let second = build_scatter();
    assert_eq!(first.placed, second.placed);
    assert_eq!(first.stats, second.stats);
    assert_eq!(first.draws.len(), second.draws.len());
    for (a, b) in first.draws.iter().zip(second.draws.iter()) {
        assert_eq!(a.family, b.family);
        assert_eq!(mesh_checksum(&a.mesh), mesh_checksum(&b.mesh));
    }
}

#[test]
fn scatter_meets_density_targets() {
    let build = build_scatter();
    let stats = &build.stats;
    assert!(!build.placed.is_empty(), "scatter placed nothing");
    assert!(
        stats.total <= MAX_SCATTER_PROPS,
        "scatter {} exceeds cap {}",
        stats.total,
        MAX_SCATTER_PROPS
    );
    assert!(
        stats.total >= 600,
        "scatter only placed {} props; expected a dense district",
        stats.total
    );
    assert!(
        stats.plaza >= 80,
        "plaza only carries {} scatter props (floor 80)",
        stats.plaza
    );
    if crate::city_chunks::cq_street_document().is_some() && stats.street_length_m > 0.0 {
        let per_100m = stats.street as f32 / stats.street_length_m * 100.0;
        assert!(
            per_100m >= 8.0,
            "street density {per_100m:.1} props/100 m below the 8.0 floor"
        );
    }
    for category in PropCategory::ALL {
        assert!(
            stats.by_category[category.index()] > 0,
            "category {} has no placed props",
            category.as_str()
        );
    }
    // Batched output: one merged draw per material bucket, not per prop.
    assert!(
        stats.meshes <= BUCKET_COUNT && stats.meshes >= 6,
        "unexpected merged draw count {}",
        stats.meshes
    );
}

#[test]
fn scatter_props_are_grounded() {
    let build = build_scatter();
    let deck = geography_cq::plaza_walk_y();
    let document = crate::city_chunks::cq_street_document();
    for prop in &build.placed {
        assert!(
            prop.pos.x.is_finite() && prop.pos.y.is_finite() && prop.pos.z.is_finite(),
            "non-finite placement {prop:?}"
        );
        let expected = match prop.zone {
            PropZone::Plaza => deck,
            PropZone::Street | PropZone::Overhead => {
                let document = document.expect("street document required for street props");
                let index = prop
                    .section_index
                    .expect("street prop carries its section index");
                let section = &document.sections[index];
                let sample = section
                    .sample(prop.station_m)
                    .expect("placed station stays inside its section");
                sample.xyz[1] + cq_roads::pavement_edge_rise_m(section)
            }
        };
        assert!(
            (prop.pos.y - expected).abs() <= 0.01,
            "{:?} at ({:.1}, {:.1}) grounded at {:.3}, expected {:.3}",
            prop.category,
            prop.pos.x,
            prop.pos.z,
            prop.pos.y,
            expected
        );
    }
}

#[test]
fn scatter_avoids_lots_monument_and_voids() {
    let build = build_scatter();
    let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);
    let apple = Vec2::new(geography_cq::APPLE_X, geography_cq::APPLE_Z);
    for prop in &build.placed {
        let p = Vec2::new(prop.pos.x, prop.pos.z);
        assert!(
            !inside_lot(p.x, p.y, 0.15),
            "{:?} at ({:.1}, {:.1}) sits inside a parcel",
            prop.category,
            p.x,
            p.y
        );
        assert!(
            p.distance(monument) >= MONUMENT_CLEAR_R_M - 1e-3,
            "{:?} at ({:.1}, {:.1}) intrudes on the monument base ring",
            prop.category,
            p.x,
            p.y
        );
        assert!(
            p.distance(apple) >= geography_cq::APPLE_PLATFORM_R_M + 4.0,
            "{:?} at ({:.1}, {:.1}) intrudes on the Apple Store platform",
            prop.category,
            p.x,
            p.y
        );
        assert!(
            !inside_pit(p.x, p.y, 1.5),
            "{:?} at ({:.1}, {:.1}) overhangs the sunken court",
            prop.category,
            p.x,
            p.y
        );
        assert!(
            !crate::subway_line1::inside_entrance_well(p.x, p.y, 1.0),
            "{:?} at ({:.1}, {:.1}) blocks a subway entrance",
            prop.category,
            p.x,
            p.y
        );
    }
}

#[test]
fn scatter_meshes_are_finite_and_use_shipped_pbr_families() {
    let build = build_scatter();
    assert!(!build.draws.is_empty());
    for draw in &build.draws {
        assert!(!draw.mesh.verts.is_empty(), "{} draw is empty", draw.family);
        assert!(
            !draw.mesh.indices.is_empty(),
            "{} draw has no faces",
            draw.family
        );
        assert_eq!(draw.mesh.indices.len() % 3, 0);
        for vertex in &draw.mesh.verts {
            assert!(
                vertex.pos.iter().all(|value| value.is_finite()),
                "{} has non-finite position",
                draw.family
            );
            assert!(
                vertex.normal.iter().all(|value| value.is_finite()),
                "{} has non-finite normal",
                draw.family
            );
            assert!(
                vertex.uv.iter().all(|value| value.is_finite()),
                "{} has non-finite uv",
                draw.family
            );
        }
        for &index in &draw.mesh.indices {
            assert!(
                (index as usize) < draw.mesh.verts.len(),
                "{} index {index} out of range",
                draw.family
            );
        }
        let dir = crate::runtime_paths::asset_path(
            crate::city_chunks::archetypes::prop_texture_dir(draw.family),
        );
        for (kind, names) in [
            ("albedo", &["albedo.jpg", "albedo.png"][..]),
            ("normal", &["normal.jpg", "normal.png"][..]),
            ("roughness", &["rough.jpg", "rough.png"][..]),
        ] {
            assert!(
                names.iter().any(|name| dir.join(name).is_file()),
                "{} is missing its {kind} map under {}",
                draw.family,
                dir.display()
            );
        }
    }
}

#[test]
fn landmark_props_includes_scatter_output() {
    let scatter = scattered_props();
    assert!(!scatter.is_empty());
    // The orange cone bucket is scatter-only: its family/tint pair proves
    // `landmark_props()` actually appended `scattered_props()`.
    let marker = scatter
        .iter()
        .find(|prop| {
            prop.texture == Some("cq_lamp_enamel")
                && (prop.tint - Vec3::new(0.95, 0.48, 0.12)).length_squared() < 1e-9
        })
        .expect("scatter cone bucket missing");
    let landmark = geography_cq::landmark_props();
    assert!(
        landmark.iter().any(|prop| {
            prop.texture == marker.texture && (prop.tint - marker.tint).length_squared() < 1e-9
        }),
        "landmark_props() did not include scattered_props()"
    );
}

#[test]
fn overhead_cables_are_anchored_to_opposing_lots() {
    let build = build_scatter();
    let document = crate::city_chunks::cq_street_document().expect("street document required");
    let tuning = cq_roads::RoadTuning::default();
    let cables: Vec<&PlacedProp> = build
        .placed
        .iter()
        .filter(|prop| prop.category == PropCategory::OverheadCable)
        .collect();
    assert!(
        !cables.is_empty(),
        "expected at least one wall-anchored overhead cable"
    );
    for cable in cables {
        let index = cable
            .section_index
            .expect("overhead cable carries its section index");
        let section = &document.sections[index];
        let sample = section
            .sample(cable.station_m)
            .expect("cable station stays inside section");
        let center = Vec2::new(sample.xyz[0], sample.xyz[2]);
        let side = Vec2::new(sample.side[0], sample.side[2]).normalize_or_zero();
        let corridor_half = cq_roads::corridor_half_m(section, &tuning);
        let span = super::placement::find_opposing_lot_span(center, side, corridor_half);
        assert!(
            span.is_some(),
            "overhead cable at ({:.1}, {:.1}) lacks two valid opposing building lots",
            cable.pos.x,
            cable.pos.z
        );
        let (anchor, total_span) = span.unwrap();
        let half = total_span * 0.5;
        let p_pos = anchor + side * half;
        let p_neg = anchor - side * half;
        assert!(
            inside_lot(p_pos.x, p_pos.y, 0.0) && inside_lot(p_neg.x, p_neg.y, 0.0),
            "overhead cable endpoints ({:.1}, {:.1}) / ({:.1}, {:.1}) are not both embedded in lots",
            p_pos.x,
            p_pos.y,
            p_neg.x,
            p_neg.y
        );
    }
}
