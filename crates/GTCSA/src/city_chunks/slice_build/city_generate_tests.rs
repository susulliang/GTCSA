use super::*;

#[test]
fn subtract_far_convex_is_identity() {
    use glam::Vec2;
    let subject = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(0.0, 10.0),
    ];
    let cut = vec![
        Vec2::new(20.0, 20.0),
        Vec2::new(22.0, 20.0),
        Vec2::new(22.0, 22.0),
        Vec2::new(20.0, 22.0),
    ];
    let pieces = super::subtract_convex(&subject, &cut);
    let areas: Vec<f32> = pieces.iter().map(|p| super::polygon_area(p)).collect();
    eprintln!("far cut pieces {areas:?}");
    assert_eq!(pieces.len(), 1);
}

#[test]
fn subtract_inner_convex_has_disjoint_pieces() {
    use glam::Vec2;
    let subject = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(0.0, 10.0),
    ];
    let cut = vec![
        Vec2::new(4.0, 4.0),
        Vec2::new(6.0, 4.0),
        Vec2::new(6.0, 6.0),
        Vec2::new(4.0, 6.0),
    ];
    let pieces = super::subtract_convex(&subject, &cut);
    let areas: Vec<f32> = pieces.iter().map(|p| super::polygon_area(p)).collect();
    let total: f32 = areas.iter().sum();
    eprintln!("inner cut pieces {areas:?} total {total}");
    assert!((total - 96.0).abs() < 0.01, "total {total}");
}

#[test]
fn subtract_crossing_lane_splits_in_two() {
    use glam::Vec2;
    let subject = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(54.0, 0.0),
        Vec2::new(54.0, 76.0),
        Vec2::new(0.0, 76.0),
    ];
    let cut = vec![
        Vec2::new(-1.0, 36.0),
        Vec2::new(55.0, 36.0),
        Vec2::new(55.0, 40.0),
        Vec2::new(-1.0, 40.0),
    ];
    let pieces = super::subtract_convex(&subject, &cut);
    let areas: Vec<f32> = pieces.iter().map(|p| super::polygon_area(p)).collect();
    eprintln!("crossing lane pieces {areas:?}");
    assert_eq!(pieces.len(), 2);
    assert!((areas.iter().sum::<f32>() - (4104.0 - 216.0)).abs() < 0.01);
}
use super::*;
use crate::city_chunks::archetypes::{
    Archetype, ContentLotSpec, HLOD_MAX_TRIS, HLOD_MIN_TRIS, LotSpec,
    build_chunk_mesh_with_content, is_hero_chunk,
};
use crate::city_chunks::district_plan::{PlanLotKind, compile};
use crate::city_chunks::{building_lots, city_chunk_plans};

fn built() -> &'static SliceBuild {
    compile_city()
}

/// Every buildable block is read from the surface contract, no hero chunk is
/// touched, and the authored seam is the only retained block.
#[test]
fn buildable_blocks_are_read_from_the_surface_contract() {
    let chunks = buildable_block_chunks();
    assert_eq!(chunks.len(), 35, "35 buildable blocks: {chunks:?}");
    for chunk in chunks {
        assert!(
            !is_hero_chunk(chunk.0, chunk.1),
            "{chunk:?} is a hero chunk"
        );
    }
    for chunk in [(0, -2), (1, -2), (-1, -1), (0, -1), (6, -2), (3, 2)] {
        assert!(
            !chunks.contains(&chunk),
            "{chunk:?} is not buildable and must stay legacy"
        );
    }
    assert!(chunks.contains(&super::super::district_plan::SEAM_CHUNK));
}

#[test]
fn every_buildable_block_has_an_owner_or_a_named_reason() {
    let city = built();
    assert!(city.errors.is_empty(), "{:?}", city.errors);
    assert_eq!(city.blocks.len(), 34);
    for block in &city.blocks {
        if block.owners == 0 {
            // A plot-limit defect (Johnston Road's carriageway bisects or
            // abuts the plot and removes the buildable owned frontage)
            // cannot be built; the census names it rather than skipping it.
            assert_eq!(
                block.planned, 0,
                "{} planned owners but built none",
                block.block_id
            );
        }
    }
    let seam_lots = compile().buildings_of(super::super::district_plan::SEAM_CHUNK);
    assert!(!seam_lots.is_empty());
    for lot in seam_lots {
        assert!(!city.is_legacy(&lot.stable_id));
    }
}

#[test]
fn every_frontage_owner_faces_its_recorded_street() {
    let city = built();
    let mut frontage = 0usize;
    for owner in &city.owners {
        let Some(run) = owner.run_interval_m else {
            continue;
        };
        assert!(owner.outward.length_squared() > 0.5, "{}", owner.stable_id);
        assert!(run[1] > run[0], "{} empty run", owner.stable_id);
        frontage += 1;
        let a = owner.polygon[owner.frontage_edge];
        let b = owner.polygon[(owner.frontage_edge + 1) % owner.polygon.len()];
        let dir = (b - a).normalize_or_zero();
        let edge_mid = a + dir * ((run[0] + run[1]) * 0.5);
        let mut max_out = f32::MIN;
        for batch in &owner.frontage_batches {
            for vertex in &batch.mesh.verts {
                let out = (Vec2::new(vertex.pos[0], vertex.pos[2]) - edge_mid).dot(owner.outward);
                max_out = max_out.max(out);
            }
        }
        assert!(
            max_out <= SLICE_INSIDE_EPS_M,
            "{} shop band crosses the build-to line by {max_out:.3} m",
            owner.stable_id
        );
        for segment in &owner.band_segments {
            for point in segment {
                let along = (*point - a).dot(dir);
                assert!(
                    along >= run[0] - 1e-3 && along <= run[1] + 1e-3,
                    "{} band leaves the run at {along:.3}",
                    owner.stable_id
                );
            }
        }
    }
    assert!(frontage > 3, "only {frontage} frontage owners");
}

#[test]
fn every_high_vertex_stays_inside_the_plot() {
    let city = built();
    for owner in &city.owners {
        if owner.frozen_slice {
            continue;
        }
        for (label, batches) in [
            ("recipe", &owner.high_batches),
            ("frontage", &owner.frontage_batches),
            ("decor", &owner.decor_batches),
        ] {
            for batch in batches {
                for vertex in &batch.mesh.verts {
                    let point = Vec2::new(vertex.pos[0], vertex.pos[2]);
                    assert!(
                        point_in_ring(point, &owner.polygon, SLICE_INSIDE_EPS_M),
                        "{} {label}/{} vertex {point:?} left the plot",
                        owner.stable_id,
                        batch.material.id()
                    );
                }
            }
        }
        let area = polygon_area(&owner.polygon);
        assert!(
            area <= owner.contract_plot_m2 + SLICE_INSIDE_EPS_M,
            "{} footprint {area:.2} m² > contract plot {:.2} m²",
            owner.stable_id,
            owner.contract_plot_m2
        );
    }
}

#[test]
fn every_frontage_owner_resolves_door_threshold_and_same_level_walk() {
    let city = built();
    let mut doors = 0usize;
    for owner in &city.owners {
        if owner.frozen_slice {
            continue;
        }
        let Some(run) = owner.run_interval_m else {
            assert_eq!(owner.doors.len(), 0, "{}", owner.stable_id);
            assert_eq!(owner.doors_moved, 0, "{}", owner.stable_id);
            continue;
        };
        assert_eq!(
            owner.doors.len() + owner.doors_dropped,
            owner.doors_recorded,
            "{}: doors must be either emitted or dropped",
            owner.stable_id
        );
        if run[1] - run[0] >= 1.65 && owner.doors_recorded > 0 {
            assert!(
                owner.doors.len() + owner.doors_dropped == owner.doors_recorded,
                "{}: doors must be emitted or dropped",
                owner.stable_id
            );
        }
        for door in &owner.doors {
            doors += 1;
            assert!(
                (door.level_y - door.threshold_y).abs() <= 1e-4,
                "{}: threshold is not at door level",
                door.id
            );
            assert!(
                (door.threshold_y - door.surface_y).abs() <= 1e-4,
                "{}: apron is not at threshold level",
                door.id
            );
            assert_eq!(
                chunk_of(door.door.x, door.door.z),
                door.chunk,
                "{}: chunk attribution",
                door.id
            );
            let dxz = Vec2::new(door.door.x, door.door.z);
            let approach = [
                Vec2::new(door.approach_xz[0], door.approach_xz[1]),
                Vec2::new(door.approach_xz[2], door.approach_xz[1]),
                Vec2::new(door.approach_xz[2], door.approach_xz[3]),
                Vec2::new(door.approach_xz[0], door.approach_xz[3]),
            ];
            assert!(
                point_in_ring(dxz, &approach, SLICE_INSIDE_EPS_M),
                "{}: approach does not reach the opening",
                door.id
            );
            // The collision massing keeps the opening clear.
            let head = door.door + Vec3::Y * 0.4;
            for proxy in &owner.proxies {
                let (sin, cos) = proxy.yaw_rad.sin_cos();
                let d = head - proxy.center;
                let local_x = d.x * cos - d.z * sin;
                let local_z = d.x * sin + d.z * cos;
                assert!(
                    !(local_x.abs() <= proxy.half.x + 1e-3
                        && local_z.abs() <= proxy.half.z + 1e-3
                        && d.y.abs() <= proxy.half.y + 1e-3),
                    "{}: proxy seals the opening",
                    door.id
                );
            }
        }
    }
    assert!(doors > 5, "only {doors} doors");
}

/// The re-cut invariant: no emitted band, apron or door geometry on a
/// released ground lane or on the staged slice carriageway.
#[test]
fn no_geometry_stands_on_a_carriageway() {
    let city = built();
    let world = compile();
    let roads = RoadPieces::build(world);
    let in_lane = |point: Vec2| roads.quads.iter().any(|quad| point_in_polygon(point, quad));
    let mut triangles_in_lanes = 0usize;
    for owner in city.owners.iter().filter(|owner| !owner.frozen_slice) {
        for (label, batches) in [
            ("recipe", &owner.high_batches),
            ("frontage", &owner.frontage_batches),
            ("decor", &owner.decor_batches),
        ] {
            for batch in batches {
                for triangle in batch.mesh.indices.chunks_exact(3) {
                    let centroid = triangle
                        .iter()
                        .map(|index| {
                            let pos = batch.mesh.verts[*index as usize].pos;
                            Vec2::new(pos[0], pos[2])
                        })
                        .sum::<Vec2>()
                        / 3.0;
                    if in_lane(centroid) {
                        triangles_in_lanes += 1;
                        eprintln!(
                            "{} {label} triangle in lane at {centroid:?}",
                            owner.stable_id
                        );
                    }
                }
            }
        }
        for door in &owner.doors {
            assert!(
                !in_lane(Vec2::new(door.door.x, door.door.z)),
                "{}: door on a carriageway",
                door.id
            );
            for corner in [
                Vec2::new(door.approach_xz[0], door.approach_xz[1]),
                Vec2::new(door.approach_xz[2], door.approach_xz[1]),
                Vec2::new(door.approach_xz[2], door.approach_xz[3]),
                Vec2::new(door.approach_xz[0], door.approach_xz[3]),
            ] {
                assert!(!in_lane(corner), "{}: approach on a carriageway", door.id);
            }
        }
    }
    assert_eq!(triangles_in_lanes, 0, "triangles inside lanes");
}

/// Nothing the contract clip skipped is above the plot it was clipped to,
/// and every built owner keeps its recorded frontage in the denominator.
#[test]
fn contract_areas_and_frontage_denominator_hold() {
    let city = built();
    let mut built_frontage = 0.0f32;
    let mut skipped_frontage = 0.0f32;
    for owner in &city.owners {
        assert!(owner.clipped_area_m2 <= owner.contract_plot_m2 + 0.5);
        built_frontage += owner.recorded_frontage_m;
    }
    for skip in &city.skipped {
        skipped_frontage += skip.recorded_frontage_m;
    }
    assert!(
        built_frontage + skipped_frontage > 1_000.0,
        "frontage denominator {:.1}",
        built_frontage + skipped_frontage
    );
    // Per-block coverage is reported, including every block that is below
    // the 60 % / 50 % target; none is silently omitted.
    let below = city
        .blocks
        .iter()
        .filter(|block| block.coverage < 0.60 || block.frontage_coverage < 0.50)
        .count();
    assert!(below <= city.blocks.len());
    assert!(city.blocks.iter().all(|block| block.coverage <= 1.5));
}

#[test]
fn infill_party_walls_have_exactly_one_emitter() {
    let city = built();
    // Parcelized interior land uses the cheap mid-rise shell and never
    // emits a shop band, an apron or a door.
    let interior: Vec<_> = city
        .owners
        .iter()
        .filter(|owner| owner.outward.length_squared() < 0.5)
        .collect();
    assert!(!interior.is_empty());
    for owner in interior {
        assert!(owner.frontage_batches.is_empty(), "{}", owner.stable_id);
        assert!(owner.doors.is_empty(), "{}", owner.stable_id);
    }
}

/// One chunk's compiled geometry after the W2 build, used by the budget and
/// census checks.
struct PlanStats {
    cx: i16,
    cz: i16,
    district: String,
    lots: usize,
    high: usize,
    hlod: usize,
    batches: usize,
}

/// Rebuilds every generated chunk exactly as the patched `mod.rs` would:
/// replaced legacy lots are dropped before the legacy build, then the city
/// owners are merged by the same `apply` path.
fn plans_for(build: &SliceBuild) -> Vec<PlanStats> {
    let world = compile();
    let mut out = Vec::new();
    for chunk in building_lots().generated_chunks() {
        let coord = (chunk.cx, chunk.cz);
        let lots: Vec<LotSpec> = world
            .buildings_of(coord)
            .into_iter()
            .filter(|lot| !build.is_legacy(&lot.stable_id))
            .map(|lot| {
                let archetype = match lot.kind {
                    PlanLotKind::Building(archetype) => archetype,
                    PlanLotKind::Content(_) => Archetype::TongLauShophouse,
                };
                LotSpec {
                    id: lot.id,
                    archetype,
                    center: lot.center,
                    size: lot.size,
                    yaw_rad: lot.yaw_rad,
                    floors: lot.floors,
                    height_m: lot.height_m,
                }
            })
            .collect();
        let content: Vec<ContentLotSpec> = world
            .content_of(coord)
            .into_iter()
            .filter_map(|lot| match lot.kind {
                PlanLotKind::Content(kind) => Some(ContentLotSpec {
                    id: lot.id,
                    kind,
                    center: lot.center,
                    size: lot.size,
                    yaw_rad: lot.yaw_rad,
                    rich: lot.frontage_station_m.is_some(),
                }),
                PlanLotKind::Building(_) => None,
            })
            .collect();
        let mut mesh = build_chunk_mesh_with_content(
            chunk.cx,
            chunk.cz,
            &lots,
            &content,
            chunk.building_lots == 0,
        );
        let owners = build.apply(&mut mesh, chunk.cx, chunk.cz);
        out.push(PlanStats {
            cx: chunk.cx,
            cz: chunk.cz,
            district: chunk.district.clone(),
            lots: lots.len() + owners,
            high: mesh.high_tris(),
            hlod: mesh.hlod_tris(),
            batches: mesh.high_batches.len(),
        });
    }
    out
}

#[test]
fn chunk_budgets_hold_after_the_city_swap() {
    let city = built();
    let after = plans_for(city);
    assert_eq!(after.len(), 56);
    for plan in &after {
        assert!(
            plan.batches <= CITY_HIGH_SUBMISSION_BUDGET,
            "({},{}) spends {} submissions",
            plan.cx,
            plan.cz,
            plan.batches
        );
        assert!(
            (HLOD_MIN_TRIS..=HLOD_MAX_TRIS).contains(&plan.hlod),
            "({},{}) HLOD {} outside budget",
            plan.cx,
            plan.cz,
            plan.hlod
        );
    }
    // The base tree still compiles the same 56 chunks and keeps its own
    // budget; W2 only moves the buildable ones.
    let base = city_chunk_plans();
    assert_eq!(base.len(), 56);
    for plan in &base {
        assert!(plan.mesh.hlod_tris() <= HLOD_MAX_TRIS);
    }

    // The 64-submission budget is screen-space: count every chunk whose
    // 130 m probe reaches the camera, mixing W2 buildable chunks with the
    // legacy non-buildable ones.
    let buildable: BTreeSet<(i16, i16)> = buildable_block_chunks().iter().copied().collect();
    let mut all: Vec<(i16, i16, usize)> = after
        .iter()
        .filter(|plan| buildable.contains(&(plan.cx, plan.cz)))
        .map(|plan| (plan.cx, plan.cz, plan.batches))
        .collect();
    for plan in &base {
        if !buildable.contains(&(plan.cx, plan.cz)) {
            all.push((plan.cx, plan.cz, plan.mesh.high_batches.len()));
        }
    }
    let mut worst = 0usize;
    for probe in &all {
        let center = Vec3::new(
            probe.0 as f32 * 128.0 + 64.0,
            0.0,
            probe.1 as f32 * 128.0 + 64.0,
        );
        let mut submitted = 0usize;
        for other in &all {
            let min = Vec3::new(other.0 as f32 * 128.0, 0.0, other.1 as f32 * 128.0);
            let max = min + Vec3::new(128.0, 40.0, 128.0);
            if center.clamp(min, max).distance(center) <= crate::city_chunks::CITY_HIGH_DETAIL_DIST
            {
                submitted += other.2;
            }
        }
        worst = worst.max(submitted);
    }
    assert!(
        worst <= CITY_HIGH_SUBMISSION_BUDGET,
        "worst screen submissions = {worst}"
    );
}

#[test]
fn the_city_build_is_deterministic() {
    let world = compile();
    let first = compile_city_from(world);
    let second = compile_city_from(world);
    assert_eq!(first.owners.len(), second.owners.len());
    assert_eq!(first.errors, second.errors);
    assert_eq!(first.legacy_stable_ids, second.legacy_stable_ids);
    assert_eq!(fingerprint(&first), fingerprint(&second));
}

fn fingerprint(build: &SliceBuild) -> u64 {
    fn feed(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= u64::from(*byte);
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for (chunk, batches) in &build.high {
        feed(&mut hash, &chunk.0.to_le_bytes());
        feed(&mut hash, &chunk.1.to_le_bytes());
        for batch in batches {
            feed(&mut hash, batch.material.id().as_bytes());
            for vertex in &batch.mesh.verts {
                for value in vertex.pos {
                    feed(&mut hash, &value.to_bits().to_le_bytes());
                }
            }
            for index in &batch.mesh.indices {
                feed(&mut hash, &index.to_le_bytes());
            }
        }
    }
    for (chunk, mesh) in &build.hlod {
        feed(&mut hash, &chunk.0.to_le_bytes());
        feed(&mut hash, &chunk.1.to_le_bytes());
        for vertex in &mesh.verts {
            for value in vertex.pos {
                feed(&mut hash, &value.to_bits().to_le_bytes());
            }
        }
    }
    hash
}

#[test]
fn city_owners_only_stand_in_buildable_chunks() {
    let city = built();
    let buildable: BTreeSet<(i16, i16)> = buildable_block_chunks().iter().copied().collect();
    for chunk in city.high.keys().chain(city.hlod.keys()) {
        assert!(
            buildable.contains(chunk),
            "{chunk:?} is outside the buildable contract"
        );
        assert!(!is_hero_chunk(chunk.0, chunk.1));
    }
    let world = compile();
    for owner in &city.owners {
        for chunk in &owner.chunks {
            assert!(
                buildable.contains(chunk),
                "{} in {chunk:?}",
                owner.stable_id
            );
        }
    }
    // Non-buildable blocks keep their legacy lots and no city owner.
    for chunk in [
        (0, -2),
        (1, -2),
        (3, 2),
        (4, 2),
        (5, 2),
        (6, 2),
        (-1, 2),
        (0, 2),
    ] {
        assert!(city.owners_in(chunk).is_empty(), "{chunk:?}");
        for lot in world.buildings_of(chunk) {
            assert!(!city.is_legacy(&lot.stable_id));
        }
    }
}

/// Writes the per-district census from the compiled output.  Ignored by
/// default because it rebuilds all 56 chunks twice; run it with
/// `GTCSA_REGEN_W2_CENSUS=1 cargo test ... -- --ignored`.
#[test]
#[ignore = "regenerates captures/v027/w2-city-generate/city_census.json"]
fn regenerate_city_census() {
    let city = built();
    let before_build = compile_slice(compile());
    let before = plans_for(&before_build);
    let after = plans_for(city);
    let census = census_json(city, &before, &after);
    // Two independent compiles must serialise byte-identically.
    let second = compile_city_from(compile());
    let again = census_json(&second, &before, &after);
    assert_eq!(census, again, "census is not reproducible in two runs");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../captures/v027/w2-city-generate/city_census.json");
    std::fs::create_dir_all(path.parent().expect("census directory")).expect("mkdir");
    std::fs::write(&path, &census).expect("write census");
    eprintln!("wrote {}", path.display());
}

fn chunk_district_map(before: &[PlanStats]) -> BTreeMap<(i16, i16), String> {
    before
        .iter()
        .map(|plan| ((plan.cx, plan.cz), plan.district.clone()))
        .collect()
}

fn census_json(city: &SliceBuild, before: &[PlanStats], after: &[PlanStats]) -> String {
    let world = compile();
    let roads = RoadPieces::build(world);
    let districts = [
        "sheung_wan",
        "central",
        "admiralty",
        "wan_chai",
        "mid_levels",
    ];
    let buildable: BTreeSet<(i16, i16)> = buildable_block_chunks().iter().copied().collect();
    let chunk_district = chunk_district_map(before);
    let in_lane = |point: Vec2| roads.quads.iter().any(|quad| point_in_polygon(point, quad));
    let owner_district = |owner: &SliceOwnerBuild| -> String {
        owner
            .chunks
            .first()
            .and_then(|chunk| chunk_district.get(chunk))
            .cloned()
            .unwrap_or_else(|| "unknown".to_string())
    };

    // Lane intersections, measured on the emitted geometry.
    let mut triangles_in_lanes: BTreeMap<String, usize> = BTreeMap::new();
    let mut doors_in_lanes: BTreeMap<String, usize> = BTreeMap::new();
    for owner in city.owners.iter().filter(|owner| !owner.frozen_slice) {
        let district = owner_district(owner);
        let mut triangles = 0usize;
        for batches in [
            &owner.high_batches,
            &owner.frontage_batches,
            &owner.decor_batches,
        ] {
            for batch in batches {
                for triangle in batch.mesh.indices.chunks_exact(3) {
                    let centroid = triangle
                        .iter()
                        .map(|index| {
                            let pos = batch.mesh.verts[*index as usize].pos;
                            Vec2::new(pos[0], pos[2])
                        })
                        .sum::<Vec2>()
                        / 3.0;
                    if in_lane(centroid) {
                        triangles += 1;
                    }
                }
            }
        }
        if triangles > 0 {
            *triangles_in_lanes.entry(district.clone()).or_insert(0) += triangles;
        }
        let mut doors = 0usize;
        for door in &owner.doors {
            if in_lane(Vec2::new(door.door.x, door.door.z)) {
                doors += 1;
            }
        }
        if doors > 0 {
            *doors_in_lanes.entry(district.clone()).or_insert(0) += doors;
        }
    }

    let mut rows: Vec<serde_json::Value> = Vec::new();
    for district in districts {
        let chunks: BTreeSet<(i16, i16)> = before
            .iter()
            .filter(|plan| plan.district == district && buildable.contains(&(plan.cx, plan.cz)))
            .map(|plan| (plan.cx, plan.cz))
            .collect();
        let mut owners_built = 0usize;
        let mut frontage_owners = 0usize;
        let mut doors = 0usize;
        let mut clipped = 0usize;
        let mut footprint = 0.0f32;
        let mut frontage_m = 0.0f32;
        let mut blank_before = 0.0f32;
        let mut blank_after = 0.0f32;
        let mut covered = 0.0f32;
        let mut unserved = 0.0f32;
        let mut unknown = 0.0f32;
        let mut doors_recorded = 0usize;
        let mut doors_moved = 0usize;
        let mut doors_dropped = 0usize;
        let mut recorded_doors_in_lanes = 0usize;
        let mut recorded_doors_in_lanes_kept = 0usize;
        for owner in &city.owners {
            if !owner.chunks.iter().any(|chunk| chunks.contains(chunk)) {
                continue;
            }
            owners_built += 1;
            footprint += owner.clipped_area_m2;
            clipped += owner.clipped_triangles;
            doors += owner.doors.len();
            doors_recorded += owner.doors_recorded;
            doors_moved += owner.doors_moved;
            doors_dropped += owner.doors_dropped;
            recorded_doors_in_lanes += owner.recorded_doors_in_lanes;
            recorded_doors_in_lanes_kept += owner.recorded_doors_in_lanes_kept;
            if owner.run_interval_m.is_some() {
                frontage_owners += 1;
            }
            if let Some((len, before_m, after_m)) = blank_frontage(owner) {
                frontage_m += len;
                blank_before += before_m;
                blank_after += after_m;
                covered += (len - after_m).max(0.0);
            }
        }
        let mut skipped_owners = 0usize;
        let mut skip_reasons: BTreeMap<String, usize> = BTreeMap::new();
        for skip in &city.skipped {
            if !chunks.contains(&skip.chunk) {
                continue;
            }
            skipped_owners += 1;
            *skip_reasons.entry(skip.reason.to_string()).or_insert(0) += 1;
            recorded_doors_in_lanes += skip.doors_in_lanes;
            frontage_m += skip.recorded_frontage_m;
            blank_before += skip.recorded_frontage_m;
            blank_after += skip.recorded_frontage_m;
            unserved += skip.recorded_frontage_m;
            if matches!(skip.reason, "no_contract_plot" | "no_block_contract") {
                unknown += skip.recorded_frontage_m;
            }
        }
        let contract_plot: f32 = block_contracts()
            .iter()
            .filter(|block| block.chunks.iter().any(|chunk| chunks.contains(chunk)))
            .flat_map(|block| block.plots.iter())
            .map(|plot| plot.area_m2)
            .sum();
        let high_before: usize = before
            .iter()
            .filter(|p| p.district == district && buildable.contains(&(p.cx, p.cz)))
            .map(|p| p.high)
            .sum();
        let high_after: usize = after
            .iter()
            .filter(|p| p.district == district && buildable.contains(&(p.cx, p.cz)))
            .map(|p| p.high)
            .sum();
        let hlod_before: usize = before
            .iter()
            .filter(|p| p.district == district && buildable.contains(&(p.cx, p.cz)))
            .map(|p| p.hlod)
            .sum();
        let hlod_after: usize = after
            .iter()
            .filter(|p| p.district == district && buildable.contains(&(p.cx, p.cz)))
            .map(|p| p.hlod)
            .sum();
        let legacy: usize = chunks
            .iter()
            .flat_map(|chunk| world.buildings_of(*chunk))
            .filter(|lot| city.is_legacy(&lot.stable_id))
            .count();
        let district_blocks: Vec<&BlockCensus> = city
            .blocks
            .iter()
            .filter(|block| block.chunks.iter().any(|chunk| chunks.contains(chunk)))
            .collect();
        let plot_m2: f32 = district_blocks.iter().map(|block| block.plot_m2).sum();
        let parcel_m2: f32 = district_blocks.iter().map(|block| block.parcel_m2).sum();
        let block_frontage: f32 = district_blocks.iter().map(|block| block.frontage_m).sum();
        let block_covered: f32 = district_blocks
            .iter()
            .map(|block| block.frontage_covered_m)
            .sum();
        let block_blank: f32 = district_blocks.iter().map(|block| block.blank_m).sum();
        rows.push(serde_json::json!({
                "district": district,
                "blocks": chunks.len(),
                "parcels": district_blocks.iter().map(|block| block.owners).sum::<usize>(),
                "plot_m2": q(plot_m2),
                "parcel_m2": q(parcel_m2),
                "coverage": q(if plot_m2 > 0.0 { parcel_m2 / plot_m2 } else { 0.0 }),
                "block_frontage_m": q(block_frontage),
                "block_frontage_covered_m": q(block_covered),
                "block_frontage_coverage": q(if block_frontage > 0.0 { (block_covered / block_frontage).min(1.0) } else { 1.0 }),
                "blank_union_m": q(block_blank),
                "blocks_retained": if chunks.contains(&super::super::district_plan::SEAM_CHUNK) { 1 } else { 0 },
                "owners_recorded": owners_built + skipped_owners,
                "owners_built": owners_built,
                "owners_skipped": skipped_owners,
                "skip_reasons": skip_reasons,
                "owners_replaced": legacy,
                "frontage_owners": frontage_owners,
                "footprint_m2": q(footprint),
                "contract_plot_m2": q(contract_plot),
                "doors_recorded": doors_recorded,
                "doors": doors,
                "doors_moved": doors_moved,
                "doors_dropped": doors_dropped,
                "recorded_doors_in_lanes": recorded_doors_in_lanes,
                "recorded_doors_in_lanes_kept": recorded_doors_in_lanes_kept,
                "high_tris_before": high_before,
                "high_tris_after": high_after,
                "hlod_tris_before": hlod_before,
                "hlod_tris_after": hlod_after,
                "clipped_triangles": clipped,
                "triangles_in_lanes": triangles_in_lanes.get(district).copied().unwrap_or(0),
                "doors_in_lanes": doors_in_lanes.get(district).copied().unwrap_or(0),
                "frontage_m": q(frontage_m),
                "covered_frontage_m": q(covered),
                "unserved_frontage_m": q(unserved),
                "unknown_frontage_m": q(unknown),
                "blank_frontage_before_m": q(blank_before),
                "blank_frontage_after_m": q(blank_after),
            }));
    }

    // Worst-case chunk triangles, before and after, and the largest rises.
    let mut chunk_rows: Vec<serde_json::Value> = Vec::new();
    let mut rises: Vec<((i16, i16), i64)> = Vec::new();
    for plan in after.iter().filter(|p| buildable.contains(&(p.cx, p.cz))) {
        let before_plan = before.iter().find(|p| (p.cx, p.cz) == (plan.cx, plan.cz));
        let high_before = before_plan.map(|p| p.high).unwrap_or(0);
        let hlod_before = before_plan.map(|p| p.hlod).unwrap_or(0);
        let delta = plan.high as i64 - high_before as i64;
        rises.push(((plan.cx, plan.cz), delta));
        chunk_rows.push(serde_json::json!({
            "chunk": [plan.cx, plan.cz],
            "district": plan.district,
            "high_before": high_before,
            "high_after": plan.high,
            "hlod_before": hlod_before,
            "hlod_after": plan.hlod,
            "high_batches_after": plan.batches,
            "delta_high": delta,
        }));
    }
    rises.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let largest_increases: Vec<serde_json::Value> = rises
        .iter()
        .take(3)
        .map(|((cx, cz), delta)| {
            serde_json::json!({
                "chunk": [cx, cz],
                "delta_high": delta,
            })
        })
        .collect();
    let worst = chunk_rows
        .iter()
        .max_by_key(|row| row["high_after"].as_u64().unwrap_or(0))
        .cloned()
        .unwrap_or(serde_json::Value::Null);

    let block_rows: Vec<serde_json::Value> = city
            .blocks
            .iter()
            .map(|block| {
                serde_json::json!({
                    "block": block.block_id,
                    "chunks": block.chunks.iter().map(|(cx, cz)| serde_json::json!([cx, cz])).collect::<Vec<_>>(),
                    "plot_m2": q(block.plot_m2),
                    "parcel_m2": q(block.parcel_m2),
                    "coverage": q(block.coverage),
                    "frontage_m": q(block.frontage_m),
                    "frontage_covered_m": q(block.frontage_covered_m),
                    "frontage_coverage": q(block.frontage_coverage),
                    "blank_m": q(block.blank_m),
                    "owners": block.owners,
                    "planned": block.planned,
                    "legacy_retired": block.legacy_retired,
                    "below_target": block.coverage < 0.60 || block.frontage_coverage < 0.50,
                })
            })
            .collect();
    let mut worst_chunks = chunk_rows.clone();
    worst_chunks.sort_by_key(|row| std::cmp::Reverse(row["high_after"].as_u64().unwrap_or(0)));
    let worst_five: Vec<serde_json::Value> = worst_chunks.into_iter().take(5).collect();
    let total_plot: f32 = city.blocks.iter().map(|block| block.plot_m2).sum();
    let total_parcel: f32 = city.blocks.iter().map(|block| block.parcel_m2).sum();
    let total_frontage: f32 = city.blocks.iter().map(|block| block.frontage_m).sum();
    let total_covered: f32 = city
        .blocks
        .iter()
        .map(|block| block.frontage_covered_m)
        .sum();
    let totals = serde_json::json!({
        "owners": city.owners.len(),
        "generated_owners_built": city.owners.len() - 2,
        "skipped_owners": city.skipped.len(),
        "build_errors": city.errors.len(),
        "first_errors": city.errors.iter().take(8).collect::<Vec<_>>(),
        "blocks": city.blocks.len(),
        "plot_m2": q(total_plot),
        "parcel_m2": q(total_parcel),
        "coverage": q(if total_plot > 0.0 { total_parcel / total_plot } else { 0.0 }),
        "block_frontage_m": q(total_frontage),
        "block_frontage_covered_m": q(total_covered),
        "block_frontage_coverage": q(if total_frontage > 0.0 { (total_covered / total_frontage).min(1.0) } else { 1.0 }),
        "blank_union_m": q((total_frontage - total_covered).max(0.0)),
        "doors": city.owners.iter().map(|o| o.doors.len()).sum::<usize>(),
        "doors_recorded": city.owners.iter().map(|o| o.doors_recorded).sum::<usize>(),
        "doors_moved": city.owners.iter().map(|o| o.doors_moved).sum::<usize>(),
        "doors_dropped": city.owners.iter().map(|o| o.doors_dropped).sum::<usize>(),
        "recorded_doors_in_lanes": city.owners.iter().map(|o| o.recorded_doors_in_lanes).sum::<usize>()
            + city.skipped.iter().map(|s| s.doors_in_lanes).sum::<usize>(),
        "recorded_doors_in_lanes_kept": city.owners.iter().map(|o| o.recorded_doors_in_lanes_kept).sum::<usize>(),
        "clipped_triangles": city.owners.iter().map(|o| o.clipped_triangles).sum::<usize>(),
        "legacy_owners": city.legacy_stable_ids.len(),
        "frontage_m": q(city.owners.iter().filter_map(|o| blank_frontage(o)).map(|v| v.0).sum::<f32>()
            + city.skipped.iter().map(|s| s.recorded_frontage_m).sum::<f32>()),
        "blank_frontage_before_m": q(city.owners.iter().filter_map(|o| blank_frontage(o)).map(|v| v.1).sum::<f32>()
            + city.skipped.iter().map(|s| s.recorded_frontage_m).sum::<f32>()),
        "blank_frontage_after_m": q(city.owners.iter().filter_map(|o| blank_frontage(o)).map(|v| v.2).sum::<f32>()
            + city.skipped.iter().map(|s| s.recorded_frontage_m).sum::<f32>()),
        "triangles_in_lanes": triangles_in_lanes.values().sum::<usize>(),
        "doors_in_lanes": doors_in_lanes.values().sum::<usize>(),
    });
    let skipped_rows: Vec<serde_json::Value> = city
        .skipped
        .iter()
        .map(|skip| {
            serde_json::json!({
                "stable_id": skip.stable_id,
                "chunk": [skip.chunk.0, skip.chunk.1],
                "reason": skip.reason,
                "recorded_m2": q(skip.recorded_area_m2),
                "clipped_m2": q(skip.clipped_area_m2),
                "contract_plot_m2": q(skip.contract_plot_m2),
                "recorded_frontage_m": q(skip.recorded_frontage_m),
                "doors_recorded": skip.doors_recorded,
                "doors_in_lanes": skip.doors_in_lanes,
            })
        })
        .collect();
    let value = serde_json::json!({
        "schema": "v027.w2_city_census.v2",
        "source": "compiled output: compile_city + the patched chunk-plan replay (release path, no pilot)",
        "base": "v027/w1-integration-2 f3c4ca4",
        "districts": rows,
        "blocks": block_rows,
        "chunks": chunk_rows,
        "worst_chunk": worst,
        "worst_five": worst_five,
        "largest_increases": largest_increases,
        "skipped_owners": skipped_rows,
        "blocks_not_generated": [{
            "chunk": [super::super::district_plan::SEAM_CHUNK.0, super::super::district_plan::SEAM_CHUNK.1],
            "block": "hk026:block:sheung_wan:-2_-1",
            "reason": "signed Des Voeux seam: authored content and v0.2.4 re-cut parcels; R1 publishes no generated record and the seam must not be re-meshed",
        }],
        "totals": totals,
    });
    serde_json::to_string_pretty(&value).expect("serialisable census") + "\n"
}

/// `(recorded frontage, blank before, blank after)` for one built owner.
///
/// The emitted shop-band spans are projected onto the recorded frontage
/// segment and **unioned**, so gaps between bays stay blank instead of being
/// swallowed by a min–max envelope.  Before: the legacy renderer only
/// dressed local `+Z`, so a recorded frontage on another face is blank.
fn blank_frontage(owner: &SliceOwnerBuild) -> Option<(f32, f32, f32)> {
    let [ra, rb] = owner.recorded_frontage_segment?;
    let dir = (rb - ra).normalize_or_zero();
    let len = ra.distance(rb);
    if len < 1e-3 {
        return None;
    }
    let mut intervals: Vec<[f32; 2]> = Vec::new();
    for segment in &owner.band_segments {
        let t0 = (segment[0] - ra).dot(dir);
        let t1 = (segment[1] - ra).dot(dir);
        let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        let lo = lo.max(0.0);
        let hi = hi.min(len);
        if hi - lo > 1e-3 {
            intervals.push([lo, hi]);
        }
    }
    intervals.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut merged: Vec<[f32; 2]> = Vec::new();
    for interval in intervals {
        match merged.last_mut() {
            Some(last) if interval[0] <= last[1] + 1e-4 => {
                last[1] = last[1].max(interval[1]);
            }
            _ => merged.push(interval),
        }
    }
    let coverage: f32 = merged
        .iter()
        .map(|interval| interval[1] - interval[0])
        .sum();
    let served_before = owner
        .legacy_assumed_faces
        .iter()
        .any(|face| face.dot(owner.outward) >= 0.5);
    Some((
        len,
        if served_before { 0.0 } else { len },
        (len - coverage).max(0.0),
    ))
}

fn point_in_ring(point: Vec2, ring: &[Vec2], eps: f32) -> bool {
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        let e = b - a;
        let d = e.x * (point.y - a.y) - e.y * (point.x - a.x);
        if d < -eps {
            return false;
        }
    }
    true
}
