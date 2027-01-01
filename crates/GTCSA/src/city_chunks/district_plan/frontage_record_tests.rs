use super::*;

use super::*;

/// Fixture digest of the world compiler.  Plan data is untouched by R1/O1.
const BASELINE_DIGEST: &str = "260db3be87213efb";

/// One non-slice chunk's host-stable shape.  Counts and material ids are
/// exact integers/strings; `aabb_mm` is the chunk AABB rounded to 10 mm on
/// every axis.  No f32 bit pattern is stored or compared.
#[derive(Clone, Copy)]
struct ConfinementBaseline {
    chunk: (i16, i16),
    verts: usize,
    indices: usize,
    /// Sorted, `|`-joined `FacadeMaterial::id` values (a set, not a digest).
    materials: &'static str,
    aabb_mm: [i32; 6],
}

/// Post-parcelization shape of every generated chunk outside the frozen
/// slice.  The baseline is the parcelized city, not the pre-parcelization
/// world, and it is host-stable: finite integer counts, material-id sets,
/// and 10 mm AABB integers instead of f32 bits.
const CONFINEMENT_CHUNKS: usize = 54;
const CONFINEMENT_BASELINE: &[ConfinementBaseline] = &[
    ConfinementBaseline {
        chunk: (-3, -2),
        verts: 18522,
        indices: 19578,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 2932, 12892],
    },
    ConfinementBaseline {
        chunk: (-3, -1),
        verts: 18375,
        indices: 19443,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [42, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-3, 0),
        verts: 4787,
        indices: 5751,
        materials: "granite_retaining_wall|hk_mosaic_tile_cream|office_concrete_grid|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 13091, 2260, 12500],
    },
    ConfinementBaseline {
        chunk: (-3, 1),
        verts: 15021,
        indices: 15993,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-3, 2),
        verts: 47577,
        indices: 48741,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [-240, 0, 300, 12500, 4712, 12640],
    },
    ConfinementBaseline {
        chunk: (-3, 3),
        verts: 22110,
        indices: 23166,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-2, -2),
        verts: 21938,
        indices: 22902,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-2, -1),
        verts: 9880,
        indices: 14460,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_modern|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks|terrazzo_podium_stone|weathered_red_brick",
        aabb_mm: [300, 0, 300, 12500, 7910, 14032],
    },
    ConfinementBaseline {
        chunk: (-2, 0),
        verts: 73631,
        indices: 75051,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-2, 1),
        verts: 15035,
        indices: 15975,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-2, 2),
        verts: 24911,
        indices: 25947,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12781, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-2, 3),
        verts: 22439,
        indices: 23451,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12640, 2932, 12500],
    },
    ConfinementBaseline {
        chunk: (-1, -2),
        verts: 10046,
        indices: 11046,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-1, 1),
        verts: 30249,
        indices: 31569,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12778, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (-1, 2),
        verts: 10804,
        indices: 15900,
        materials: "brutalist_board_concrete|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [200, 0, 300, 12500, 9720, 12500],
    },
    ConfinementBaseline {
        chunk: (-1, 3),
        verts: 7420,
        indices: 10824,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks|terrazzo_podium_stone|weathered_red_brick|wet_hk_asphalt",
        aabb_mm: [300, 0, 300, 12870, 9840, 12500],
    },
    ConfinementBaseline {
        chunk: (0, -2),
        verts: 3980,
        indices: 5844,
        materials: "brutalist_board_concrete|curtain_glass_modern|granite_retaining_wall|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks|terrazzo_podium_stone|weathered_red_brick",
        aabb_mm: [300, 0, 300, 12500, 22290, 12500],
    },
    ConfinementBaseline {
        chunk: (0, 1),
        verts: 18323,
        indices: 19323,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [0, 0, 300, 12500, 2932, 12500],
    },
    ConfinementBaseline {
        chunk: (0, 2),
        verts: 9556,
        indices: 14028,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks|terrazzo_podium_stone|weathered_red_brick",
        aabb_mm: [300, 0, 300, 12500, 10070, 12500],
    },
    ConfinementBaseline {
        chunk: (0, 3),
        verts: 7024,
        indices: 10284,
        materials: "brutalist_board_concrete|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks|wet_hk_asphalt",
        aabb_mm: [300, 0, 300, 13095, 9750, 12500],
    },
    ConfinementBaseline {
        chunk: (1, -2),
        verts: 4868,
        indices: 7176,
        materials: "brutalist_board_concrete|curtain_glass_modern|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks|terrazzo_podium_stone",
        aabb_mm: [-590, 0, 300, 12500, 20770, 12500],
    },
    ConfinementBaseline {
        chunk: (1, -1),
        verts: 72539,
        indices: 73959,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 13127, 2932, 12500],
    },
    ConfinementBaseline {
        chunk: (1, 0),
        verts: 2176,
        indices: 3228,
        materials: "brutalist_board_concrete|curtain_glass_modern|office_concrete_grid|sidewalk_paving_blocks|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 21180, 12500],
    },
    ConfinementBaseline {
        chunk: (1, 1),
        verts: 3281,
        indices: 4173,
        materials: "granite_retaining_wall|hk_mosaic_tile_cream|office_concrete_grid|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 2260, 12500],
    },
    ConfinementBaseline {
        chunk: (1, 2),
        verts: 4104,
        indices: 5076,
        materials: "granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 2260, 12500],
    },
    ConfinementBaseline {
        chunk: (1, 3),
        verts: 14466,
        indices: 15486,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (2, -2),
        verts: 2376,
        indices: 3564,
        materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 560, 15200],
    },
    ConfinementBaseline {
        chunk: (2, -1),
        verts: 4800,
        indices: 5724,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid",
        aabb_mm: [0, 0, 300, 12500, 1900, 12500],
    },
    ConfinementBaseline {
        chunk: (2, 0),
        verts: 26228,
        indices: 27264,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12774],
    },
    ConfinementBaseline {
        chunk: (2, 1),
        verts: 34346,
        indices: 35442,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 0, 12500, 2932, 12500],
    },
    ConfinementBaseline {
        chunk: (2, 2),
        verts: 3911,
        indices: 4827,
        materials: "granite_retaining_wall|hk_mosaic_tile_cream|office_concrete_grid|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 2260, 12500],
    },
    ConfinementBaseline {
        chunk: (2, 3),
        verts: 14645,
        indices: 15609,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (3, -2),
        verts: 2376,
        indices: 3564,
        materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 560, 15200],
    },
    ConfinementBaseline {
        chunk: (3, -1),
        verts: 2376,
        indices: 3564,
        materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [200, 0, 300, 12500, 560, 15200],
    },
    ConfinementBaseline {
        chunk: (3, 0),
        verts: 2838,
        indices: 3762,
        materials: "granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 2260, 12500],
    },
    ConfinementBaseline {
        chunk: (3, 1),
        verts: 8876,
        indices: 9804,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12781, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (3, 2),
        verts: 10172,
        indices: 14916,
        materials: "corrugated_roll_shutter|curtain_glass_warm|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks|weathered_red_brick",
        aabb_mm: [300, 0, 300, 12500, 3500, 12500],
    },
    ConfinementBaseline {
        chunk: (3, 3),
        verts: 22080,
        indices: 23136,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (4, -2),
        verts: 2376,
        indices: 3564,
        materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 560, 15200],
    },
    ConfinementBaseline {
        chunk: (4, -1),
        verts: 2376,
        indices: 3564,
        materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [200, 0, 300, 12500, 560, 15200],
    },
    ConfinementBaseline {
        chunk: (4, 0),
        verts: 1676,
        indices: 2496,
        materials: "granite_retaining_wall|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 560, 12500],
    },
    ConfinementBaseline {
        chunk: (4, 2),
        verts: 8696,
        indices: 12756,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_warm|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 8570, 12500],
    },
    ConfinementBaseline {
        chunk: (4, 3),
        verts: 24779,
        indices: 25815,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (5, -2),
        verts: 2376,
        indices: 3564,
        materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 560, 15200],
    },
    ConfinementBaseline {
        chunk: (5, -1),
        verts: 7720,
        indices: 11328,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_modern|curtain_glass_warm|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 10120, 12500],
    },
    ConfinementBaseline {
        chunk: (5, 0),
        verts: 1752,
        indices: 2628,
        materials: "granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 560, 12500],
    },
    ConfinementBaseline {
        chunk: (5, 2),
        verts: 8820,
        indices: 12960,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_warm|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 239, 12500, 10150, 12500],
    },
    ConfinementBaseline {
        chunk: (5, 3),
        verts: 20385,
        indices: 21417,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [300, 0, 300, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (6, -2),
        verts: 2376,
        indices: 3564,
        materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 560, 15200],
    },
    ConfinementBaseline {
        chunk: (6, -1),
        verts: 8840,
        indices: 12972,
        materials: "corrugated_roll_shutter|curtain_glass_warm|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12555, 3600, 12500],
    },
    ConfinementBaseline {
        chunk: (6, 0),
        verts: 10872,
        indices: 15984,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_warm|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 10500, 12500],
    },
    ConfinementBaseline {
        chunk: (6, 1),
        verts: 23931,
        indices: 24999,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
        aabb_mm: [0, 0, 200, 12500, 4712, 12500],
    },
    ConfinementBaseline {
        chunk: (6, 2),
        verts: 7964,
        indices: 11712,
        materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_warm|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 239, 12500, 10230, 12500],
    },
    ConfinementBaseline {
        chunk: (6, 3),
        verts: 3356,
        indices: 4272,
        materials: "granite_retaining_wall|hk_mosaic_tile_cream|office_concrete_grid|sidewalk_paving_blocks",
        aabb_mm: [300, 0, 300, 12500, 2260, 12500],
    },
];

/// 10 mm is two orders of magnitude below the smallest authored move (the
/// 0.5 m lane buffer, the 0.35 m build-to setback, a 12 m parcel width),
/// while cross-host f32/libm drift on ~100 m coordinates is sub-millimetre.
/// Rounding to 10 mm absorbs codegen noise but still catches a real parcel,
/// lane, massing or road move.
fn millimetres(value: f32) -> i32 {
    (value * 100.0).round() as i32
}

/// `(verts, indices, sorted material ids, AABB in 10 mm units)`.
fn chunk_shape(plan: &crate::city_chunks::CityChunkPlan) -> (usize, usize, String, [i32; 6]) {
    let mut materials: std::collections::BTreeSet<&'static str> = std::collections::BTreeSet::new();
    let mut verts = plan.mesh.hlod.verts.len();
    let mut indices = plan.mesh.hlod.indices.len();
    for batch in &plan.mesh.high_batches {
        verts += batch.mesh.verts.len();
        indices += batch.mesh.indices.len();
        materials.insert(batch.material.id());
    }
    let aabb = &plan.mesh.aabb;
    (
        verts,
        indices,
        materials.into_iter().collect::<Vec<_>>().join("|"),
        [
            millimetres(aabb.min.x),
            millimetres(aabb.min.y),
            millimetres(aabb.min.z),
            millimetres(aabb.max.x),
            millimetres(aabb.max.y),
            millimetres(aabb.max.z),
        ],
    )
}

#[test]
fn frontage_records_cover_every_generated_parcel() {
    let world = compile();
    let mut expected: BTreeSet<(i16, i16, String)> = BTreeSet::new();
    let mut chunks: Vec<(i16, i16)> = crate::city_chunks::building_lots()
        .generated_chunks()
        .map(|chunk| (chunk.cx, chunk.cz))
        .filter(|chunk| *chunk != SEAM_CHUNK)
        .collect();
    chunks.sort();
    for chunk in chunks {
        for lot in world.buildings_of(chunk) {
            expected.insert((chunk.0, chunk.1, lot.stable_id));
        }
    }
    let generated: Vec<&FrontageRecord> = world
        .frontage_records
        .iter()
        .filter(|record| record.source == "generated")
        .collect();
    assert_eq!(generated.len(), expected.len(), "one record per parcel");
    assert!(
        generated.len() > 400,
        "the generated city lost parcels: {}",
        generated.len()
    );

    let mut seen = BTreeSet::new();
    let mut frontage = 0usize;
    let mut interior = 0usize;
    for record in &generated {
        assert_eq!(record.schema, FRONTAGE_RECORD_SCHEMA);
        assert_eq!(record.chunks.len(), 1, "{} chunk count", record.stable_id);
        assert!(
            seen.insert(record.stable_id.clone()),
            "duplicate stable id {}",
            record.stable_id
        );
        assert!(
            expected.contains(&(
                record.chunks[0].0,
                record.chunks[0].1,
                record.stable_id.clone()
            )),
            "{} is not a compiled parcel",
            record.stable_id
        );
        assert_eq!(record.polygon.len(), 4);
        let ring: Vec<Vec2> = record
            .polygon
            .iter()
            .map(|point| Vec2::new(point[0], point[1]))
            .collect();
        assert!(
            ring_signed_area(&ring) > 0.0,
            "{} ring is not CCW",
            record.stable_id
        );
        assert!(record.owner_id.starts_with("owner:"));
        assert!(record.support.y_m().is_finite());
        assert!(
            record
                .party_walls
                .iter()
                .all(|wall| { wall.edge < 4 && wall.length_m >= PARTY_WALL_MIN_OVERLAP_M })
        );
        match record.kind {
            FrontageKind::Frontage => {
                frontage += 1;
                assert!(record.frontage_edge.is_some());
                assert!(record.street.is_some());
                assert!(
                    !record.sockets.is_empty(),
                    "{} has no opening",
                    record.stable_id
                );
                assert!(record.public_frontage_m > 0.0);
                assert!(record.sockets.iter().all(|socket| socket.edge < 4));
                let anchor = record.street.as_ref().expect("street anchor");
                assert!(anchor.width_m > 0.0);
                assert!(anchor.build_to_m >= 0.0);
                assert!(anchor.station_lo_m <= anchor.station_hi_m);
            }
            FrontageKind::Interior => {
                interior += 1;
                assert!(record.frontage_edge.is_none());
                assert!(record.street.is_none());
                assert!(record.sockets.is_empty());
                assert_eq!(record.recipe, FrontageRecipe::MidRiseInfill);
                assert_eq!(record.public_frontage_m, 0.0);
            }
        }
        for wall in &record.party_walls {
            let neighbour = world.frontage_record(&wall.neighbour).unwrap_or_else(|| {
                panic!(
                    "{} names {} with no record",
                    record.stable_id, wall.neighbour
                )
            });
            assert_eq!(neighbour.chunks, record.chunks, "party wall crosses chunks");
        }
    }
    assert_eq!(seen.len(), expected.len());
    assert!(frontage > 0, "no parcel fronts a lane");
    assert!(interior > 0, "every parcel fronts a lane");

    let mut ranks: Vec<u32> = generated
        .iter()
        .filter_map(|record| record.detail_rank)
        .collect();
    assert_eq!(ranks.len(), generated.len(), "every parcel is ranked");
    ranks.sort_unstable();
    ranks.dedup();
    assert_eq!(ranks.len(), generated.len(), "detail ranks are unique");

    let owner_count = world
        .frontage_records
        .iter()
        .map(|record| record.owner_id.as_str())
        .collect::<BTreeSet<_>>()
        .len();
    assert_eq!(
        owner_count,
        world.frontage_records.len(),
        "owner ids are unique"
    );

    for parcel in &FROZEN_SLICE_PARCELS {
        assert!(
            generated.iter().any(|record| record
                .slice
                .as_ref()
                .is_some_and(|slice| slice.parcel_id == parcel.parcel_id)),
            "no generated parcel binds {}",
            parcel.parcel_id
        );
    }
}

#[test]
fn frozen_slice_records_bind_the_contract_ids() {
    let world = compile();
    let megablock = world
        .frontage_record("hk026:parcel:wan_chai:megablock_east")
        .expect("megablock record");
    let workshop = world
        .frontage_record("hk026:parcel:wan_chai:workshop_east")
        .expect("workshop record");

    assert_eq!(megablock.source, "slice_contract");
    assert_eq!(megablock.owner_id, "hk026:owner:d4:wan_chai_megablock_east");
    assert_eq!(megablock.chunks, vec![(4, 1), (5, 1)]);
    assert_eq!(megablock.kind, FrontageKind::Frontage);
    assert_eq!(megablock.recipe, FrontageRecipe::PerforatedMegablock);
    assert_eq!(megablock.support, SupportLevel::Footpath(SLICE_DATUM_Y_M));
    assert_eq!(megablock.frontage_edge, Some(2));
    assert_eq!(
        megablock.polygon,
        FROZEN_SLICE_PARCELS[0].plot_limit.to_vec()
    );
    let collector = megablock.street.as_ref().expect("collector anchor");
    assert_eq!(collector.street_id, FROZEN_SLICE_COLLECTOR_ID);
    assert_eq!(collector.width_m, 9.0);
    assert!(
        (collector.build_to_m - 7.07).abs() < 0.1,
        "megablock build-to {:.3}",
        collector.build_to_m
    );
    assert!(collector.station_lo_m < collector.station_hi_m);

    assert_eq!(workshop.source, "slice_contract");
    assert_eq!(workshop.owner_id, "hk026:owner:d4:wan_chai_workshop_east");
    assert_eq!(workshop.chunks, vec![(4, 1)]);
    assert_eq!(workshop.recipe, FrontageRecipe::RecessedServiceBase);
    assert_eq!(
        workshop.polygon,
        FROZEN_SLICE_PARCELS[1].plot_limit.to_vec()
    );
    let service = workshop.street.as_ref().expect("service anchor");
    assert_eq!(service.street_id, FROZEN_SLICE_SERVICE_ID);
    assert_eq!(service.width_m, FROZEN_SLICE_SERVICE_WIDTH_M);
    assert!((service.build_to_m - 3.0).abs() < 1e-3);

    // Every authored door reconstructs its exact contract position, keeps
    // its own chunk and its own level.
    for (record, fixture) in [
        (&megablock, &FROZEN_SLICE_PARCELS[0]),
        (&workshop, &FROZEN_SLICE_PARCELS[1]),
    ] {
        assert_eq!(record.sockets.len(), fixture.doors.len());
        let ring: Vec<Vec2> = record
            .polygon
            .iter()
            .map(|point| Vec2::new(point[0], point[1]))
            .collect();
        for (socket, door) in record.sockets.iter().zip(fixture.doors) {
            assert_eq!(socket.id, door.id);
            assert_eq!(socket.kind, FrontageSocketKind::Door);
            assert_eq!(socket.chunk, door.chunk);
            assert_eq!(socket.level, door.level);
            assert!((socket.level_y_m - door.pos[1]).abs() < 1e-6);
            let a = ring[socket.edge];
            let b = ring[(socket.edge + 1) % ring.len()];
            let midpoint = (a + b) * 0.5;
            let dir = (b - a).normalize_or_zero();
            let point = midpoint + dir * socket.along_m + frontage_outward(a, b) * socket.offset_m;
            assert!(
                (point.x - door.pos[0]).abs() < 1e-3 && (point.y - door.pos[2]).abs() < 1e-3,
                "{} reconstructs to {point:?}",
                door.id
            );
        }
    }
    assert_eq!(
        megablock.sockets[1].chunk,
        (5, 1),
        "the upper door crosses into chunk 5,1"
    );
    assert_ne!(megablock.sockets[0].chunk, megablock.sockets[1].chunk);

    // The frozen constants still describe the committed district parcels.
    let districts = compile_districts();
    for fixture in &FROZEN_SLICE_PARCELS {
        let parcel = districts
            .parcels
            .iter()
            .find(|row| row.id == fixture.parcel_id)
            .unwrap_or_else(|| panic!("{} missing from the district compile", fixture.parcel_id));
        let centroid = fixture
            .plot_limit
            .iter()
            .fold(Vec2::ZERO, |sum, point| sum + Vec2::new(point[0], point[1]))
            / fixture.plot_limit.len() as f32;
        assert!(
            point_in_polygon(centroid, &parcel.polygon),
            "{} plot limit centre left the authored parcel",
            fixture.parcel_id
        );
        let parcel_min = parcel
            .polygon
            .iter()
            .fold(Vec2::splat(f32::MAX), |a, b| a.min(*b));
        let parcel_max = parcel
            .polygon
            .iter()
            .fold(Vec2::splat(f32::MIN), |a, b| a.max(*b));
        for corner in fixture.plot_limit {
            assert!(
                corner[0] >= parcel_min.x - 0.01
                    && corner[0] <= parcel_max.x + 0.01
                    && corner[1] >= parcel_min.y - 0.01
                    && corner[1] <= parcel_max.y + 0.01,
                "{} plot limit corner {corner:?} left the authored parcel",
                fixture.parcel_id
            );
        }
        let record = world
            .frontage_record(fixture.parcel_id)
            .expect("slice record");
        assert_eq!(
            FrontageRecipe::from_document(&parcel.recipe),
            Some(record.recipe),
            "{} recipe drift",
            fixture.parcel_id
        );
    }
}

#[test]
fn frontage_records_serialise_stably() {
    let world = compile();
    let first = world.frontage_records_json();
    let second = compile().frontage_records_json();
    assert_eq!(first, second, "two compiles serialise differently");
    assert!(first.contains(FRONTAGE_RECORD_SCHEMA));
    assert!(first.contains(FROZEN_SLICE_ID));
    assert!(first.contains("hk026:parcel:wan_chai:megablock_east"));
    let parsed: Value = serde_json::from_str(&first).expect("record document parses");
    assert_eq!(
        parsed["record_count"].as_u64().unwrap() as usize,
        world.frontage_records.len()
    );
    assert_eq!(
        parsed["records"].as_array().unwrap().len(),
        world.frontage_records.len()
    );
}

#[test]
fn near_handoff_guard_accepts_parity_and_catches_drift() {
    let world = compile();
    let record = world
        .frontage_records
        .iter()
        .find(|record| record.kind == FrontageKind::Frontage)
        .expect("a lane-facing parcel");
    let lod0_materials = ["curtain_glass_warm", "hk_mosaic_tile_cream"];
    let lod1_materials = ["curtain_glass_warm"];
    let parity = NearHandoff {
        lod0: record,
        lod1: record,
        lod0_materials: &lod0_materials,
        lod1_materials: &lod1_materials,
    };
    assert!(check_near_handoff(&parity).is_empty());

    let mut drifted = record.clone();
    drifted.sockets[0].along_m += FRONTAGE_HANDOFF_EPS_M + 0.01;
    let drift = NearHandoff {
        lod0: record,
        lod1: &drifted,
        lod0_materials: &lod0_materials,
        lod1_materials: &lod1_materials,
    };
    assert!(check_near_handoff(&drift).contains(&HandoffViolation::SocketDrift));

    let mut dropped = record.clone();
    dropped.sockets.pop();
    let missing = NearHandoff {
        lod0: record,
        lod1: &dropped,
        lod0_materials: &lod0_materials,
        lod1_materials: &lod1_materials,
    };
    assert!(check_near_handoff(&missing).contains(&HandoffViolation::SocketCountMismatch));

    let mut renamed = record.clone();
    renamed.owner_id.push_str("/other");
    let owner = NearHandoff {
        lod0: record,
        lod1: &renamed,
        lod0_materials: &lod0_materials,
        lod1_materials: &lod1_materials,
    };
    assert!(check_near_handoff(&owner).contains(&HandoffViolation::OwnerMismatch));

    let extra = ["curtain_glass_warm", "unbudgeted_material"];
    let material = NearHandoff {
        lod0: record,
        lod1: record,
        lod0_materials: &lod0_materials,
        lod1_materials: &extra,
    };
    assert!(check_near_handoff(&material).contains(&HandoffViolation::MaterialMissing));
}

#[test]
fn chunk_handoff_guard_catches_prism_and_budget_drift() {
    let world = compile();
    let owners: Vec<String> = world
        .frontage_records
        .iter()
        .filter(|record| record.chunks.contains(&(4, 1)))
        .map(|record| record.owner_id.clone())
        .collect();
    let sockets: usize = world
        .frontage_records
        .iter()
        .filter(|record| record.chunks.contains(&(4, 1)))
        .map(|record| record.sockets.len())
        .sum();
    let bounds = [600.0, 128.0, 664.0, 196.0];

    fn handoff<'a>(
        owners: &'a [String],
        hlod_owners: &'a [String],
        sockets: usize,
        hlod_sockets: usize,
        hlod_xz: [f32; 4],
        hlod_tris: usize,
        roofline_cap: bool,
    ) -> ChunkHandoff<'a> {
        ChunkHandoff {
            owner_ids: owners,
            hlod_owner_ids: hlod_owners,
            record_sockets: sockets,
            high_sockets: sockets,
            hlod_sockets,
            high_xz: [600.0, 128.0, 664.0, 196.0],
            hlod_xz,
            hlod_tris,
            min_tris: 800,
            max_tris: 1_500,
            roofline_cap,
        }
    }

    assert!(
        check_chunk_handoff(&handoff(
            &owners, &owners, sockets, sockets, bounds, 1_200, true
        ))
        .is_empty()
    );

    let mut prism_xz = bounds;
    prism_xz[0] += FRONTAGE_HANDOFF_EPS_M + 0.01;
    assert!(
        check_chunk_handoff(&handoff(
            &owners, &owners, sockets, sockets, prism_xz, 1_200, true
        ))
        .contains(&HandoffViolation::ProxyDrift)
    );

    assert!(
        check_chunk_handoff(&handoff(
            &owners, &owners, sockets, sockets, bounds, 700, true
        ))
        .contains(&HandoffViolation::TriangleBudget)
    );

    assert!(
        check_chunk_handoff(&handoff(
            &owners, &owners, sockets, sockets, bounds, 1_200, false
        ))
        .contains(&HandoffViolation::RooflineMissing)
    );

    let mut fewer_owners = owners.clone();
    fewer_owners.pop();
    assert!(
        check_chunk_handoff(&handoff(
            &owners,
            &fewer_owners,
            sockets,
            sockets,
            bounds,
            1_200,
            true
        ))
        .contains(&HandoffViolation::OwnerMismatch)
    );

    assert!(
        check_chunk_handoff(&handoff(
            &owners,
            &owners,
            sockets,
            sockets + 1,
            bounds,
            1_200,
            true
        ))
        .contains(&HandoffViolation::SocketCountMismatch)
    );
}
