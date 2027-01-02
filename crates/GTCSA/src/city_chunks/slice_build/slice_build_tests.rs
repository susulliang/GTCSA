use super::*;

use super::*;
use crate::city_chunks::archetypes::{HLOD_MAX_TRIS, HLOD_MIN_TRIS, is_hero_chunk};
use crate::city_chunks::city_chunk_plans;
use crate::city_chunks::district_plan::{
    ChunkHandoff, FrontageSocketKind, NearHandoff, check_chunk_handoff, check_near_handoff, compile,
};
use crate::city_chunks::expansion_colliders;

const SLICE: [(i16, i16); 2] = [(4, 1), (5, 1)];

fn world() -> &'static crate::city_chunks::district_plan::CompiledWorld {
    compile()
}

fn build() -> SliceBuild {
    compile_slice(world())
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

#[test]
fn both_contract_owners_build_without_an_error_branch() {
    let slice = build();
    assert!(
        slice.errors.is_empty(),
        "the frozen slice must build: {:?}",
        slice.errors
    );
    assert_eq!(slice.owners.len(), 2);
    let owners: BTreeSet<&str> = slice.owners.iter().map(|o| o.owner_id.as_str()).collect();
    assert!(owners.contains("hk026:owner:d4:wan_chai_megablock_east"));
    assert!(owners.contains("hk026:owner:d4:wan_chai_workshop_east"));
    for owner in &slice.owners {
        assert!(
            !owner.high_batches.is_empty(),
            "{} has no recipe geometry",
            owner.stable_id
        );
        assert!(
            !owner.frontage_batches.is_empty(),
            "{} has no shop frontage",
            owner.stable_id
        );
        assert!(
            owner.high_tris() > 100,
            "{} recipe is trivial ({} tris)",
            owner.stable_id,
            owner.high_tris()
        );
        assert_eq!(
            owner.doors.len(),
            2,
            "{} lost a contract door",
            owner.stable_id
        );
    }
}

impl SliceOwnerBuild {
    fn high_tris(&self) -> usize {
        self.high_batches
            .iter()
            .map(|batch| batch.mesh.indices.len() / 3)
            .sum()
    }
}

#[test]
fn frontage_faces_the_recorded_street_not_the_assumed_plus_z_face() {
    let slice = build();
    for owner in &slice.owners {
        // The record's outward normal is the contract's street side.  The
        // workshop frontage is the north edge, so it faces -Z; a renderer
        // decorating a lot's local +Z would have dressed the rear.
        let expected = if owner.stable_id.contains("workshop") {
            -1.0
        } else {
            1.0
        };
        assert!(
            (owner.outward.y - expected).abs() < 1e-3,
            "{} outward {:?}",
            owner.stable_id,
            owner.outward
        );
        for assumed in &owner.legacy_assumed_faces {
            assert!(
                assumed.dot(owner.outward) < 0.5,
                "{} still decorates its old +Z face {:?}",
                owner.stable_id,
                assumed
            );
        }
        let ring = &owner.polygon;
        let edge = owner.frontage_edge;
        let edge_mid = (ring[edge] + ring[(edge + 1) % ring.len()]) * 0.5;
        let mut max_out = f32::MIN;
        let mut min_out = f32::MAX;
        for batch in &owner.frontage_batches {
            for vertex in &batch.mesh.verts {
                let out = (Vec2::new(vertex.pos[0], vertex.pos[2]) - edge_mid).dot(owner.outward);
                max_out = max_out.max(out);
                min_out = min_out.min(out);
            }
        }
        assert!(
            max_out <= SLICE_INSIDE_EPS_M,
            "{} shop band crosses the build-to line by {max_out:.3} m",
            owner.stable_id
        );
        assert!(
            min_out >= -5.0,
            "{} shop band is {:.2} m behind the wall",
            owner.stable_id,
            -min_out
        );
    }
}

#[test]
fn apron_never_exceeds_the_plot_polygon() {
    let slice = build();
    for owner in &slice.owners {
        for (label, batches) in [
            ("recipe", &owner.high_batches),
            ("frontage", &owner.frontage_batches),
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
        assert!(
            owner.apron_before_m > owner.apron_after_m + 1e-3,
            "{}: the clip never met an apron ({:.3} -> {:.3} m)",
            owner.stable_id,
            owner.apron_before_m,
            owner.apron_after_m
        );
        assert!(
            owner.apron_after_m <= SLICE_INSIDE_EPS_M,
            "{}: apron still {:.3} m past the line",
            owner.stable_id,
            owner.apron_after_m
        );
    }
}

#[test]
fn every_door_resolves_door_threshold_and_same_level_sidewalk() {
    let slice = build();
    let mut crossed = false;
    for owner in &slice.owners {
        for door in &owner.doors {
            let dxz = Vec2::new(door.door.x, door.door.z);
            assert!(
                point_in_ring(
                    dxz,
                    &[
                        Vec2::new(door.approach_xz[0], door.approach_xz[1]),
                        Vec2::new(door.approach_xz[2], door.approach_xz[1]),
                        Vec2::new(door.approach_xz[2], door.approach_xz[3]),
                        Vec2::new(door.approach_xz[0], door.approach_xz[3]),
                    ],
                    SLICE_INSIDE_EPS_M,
                ),
                "{}: approach does not reach the opening",
                door.id
            );
            assert!(
                (door.level_y - door.threshold_y).abs() <= 1e-4,
                "{}: threshold {:.3} is not at door level {:.3}",
                door.id,
                door.threshold_y,
                door.level_y
            );
            assert!(
                (door.threshold_y - door.surface_y).abs() <= 1e-4,
                "{}: walk {:.3} is not at threshold level {:.3}",
                door.id,
                door.surface_y,
                door.threshold_y
            );
            assert!(
                (door.surface_y - SLICE_DATUM_Y_M).abs() <= 1e-4
                    || (door.surface_y - SLICE_UPPER_LEVEL_Y_M).abs() <= 1e-4,
                "{}: unexpected walk level {:.3}",
                door.id,
                door.surface_y
            );
            assert!(
                !door.surface_id.is_empty(),
                "{}: no approach surface id",
                door.id
            );
            assert_eq!(
                chunk_of(door.door.x, door.door.z),
                door.chunk,
                "{}: chunk attribution",
                door.id
            );
            assert!(
                door.door.y >= SLICE_DATUM_Y_M - 1e-3,
                "{}: opening below the datum",
                door.id
            );
            if door.level == "terrace" && door.chunk == (5, 1) {
                crossed = true;
            }
        }
    }
    assert!(crossed, "the cross-chunk upper door no longer lands in 5,1");
    // The record's own sockets are all consumed, none duplicated.
    for fixture in &FROZEN_SLICE_PARCELS {
        let record = world().frontage_record(fixture.parcel_id).expect("record");
        assert_eq!(
            record
                .sockets
                .iter()
                .filter(|socket| socket.kind == FrontageSocketKind::Door)
                .count(),
            record.sockets.len()
        );
        let owner = slice
            .owners
            .iter()
            .find(|owner| owner.stable_id == fixture.parcel_id)
            .expect("owner");
        assert_eq!(owner.doors.len(), record.sockets.len());
        for (built, socket) in owner.doors.iter().zip(&record.sockets) {
            assert_eq!(built.id, socket.id);
            assert!((built.door.y - socket.level_y_m).abs() <= 1e-5);
            assert_eq!(built.level, socket.level);
        }
    }
}

#[test]
fn handoff_guards_pass_with_sockets_intact() {
    let slice = build();
    let plans = city_chunk_plans();
    for chunk in SLICE {
        let owners = slice.owners_in(chunk);
        assert!(!owners.is_empty(), "no owner in {chunk:?}");
        let owner_ids: Vec<String> = owners.iter().map(|o| o.owner_id.clone()).collect();
        let sockets = slice.sockets_in(chunk);

        // 130 m handoff: the same owners, the same openings, the same
        // massing bounds, a roofline and a chunk HLOD inside budget.
        let mut massing = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut hlod = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for owner in &owners {
            massing = union_xz(massing, owner.massing_xz);
            hlod = union_xz(hlod, owner.hlod_xz);
        }
        assert_eq!(massing, hlod, "{chunk:?}: HLOD prism moved the massing");
        let plan = plans
            .iter()
            .find(|plan| (plan.cx, plan.cz) == chunk)
            .expect("slice chunk plan");
        let violations = check_chunk_handoff(&ChunkHandoff {
            owner_ids: &owner_ids,
            hlod_owner_ids: &owner_ids,
            record_sockets: sockets,
            high_sockets: sockets,
            hlod_sockets: sockets,
            high_xz: massing,
            hlod_xz: hlod,
            hlod_tris: plan.mesh.hlod_tris(),
            min_tris: HLOD_MIN_TRIS,
            max_tris: HLOD_MAX_TRIS,
            roofline_cap: owners.iter().all(|owner| {
                owner.high_batches.iter().any(|batch| {
                    batch
                        .mesh
                        .verts
                        .iter()
                        .any(|v| v.pos[1] > owner.support_y + 4.0)
                })
            }),
        });
        assert!(violations.is_empty(), "{chunk:?}: {violations:?}");
        assert!(
            (HLOD_MIN_TRIS..=HLOD_MAX_TRIS).contains(&plan.mesh.hlod_tris()),
            "{chunk:?}: HLOD {} outside budget",
            plan.mesh.hlod_tris()
        );
        assert!(
            slice.hlod_tris_in(chunk) > 0,
            "{chunk:?}: the slice added nothing to the HLOD"
        );

        // 48 m handoff: the near batch keeps every identifier, socket and
        // material the record publishes.  A kit material the chunk does not
        // already draw is folded into a family it does draw, so LOD1 can
        // only name materials LOD0 submits.
        let chunk_materials: Vec<&str> = plan
            .mesh
            .high_batches
            .iter()
            .map(|batch| batch.material.id())
            .collect();
        for owner in &owners {
            let record = world().frontage_record(&owner.stable_id).expect("record");
            let kit_materials: Vec<&str> = owner
                .frontage_batches
                .iter()
                .map(|batch| batch.material.id())
                .filter(|id| chunk_materials.contains(id))
                .collect();
            let near = check_near_handoff(&NearHandoff {
                lod0: record,
                lod1: record,
                lod0_materials: &chunk_materials,
                lod1_materials: &kit_materials,
            });
            assert!(near.is_empty(), "{}: {near:?}", owner.stable_id);
            assert!(
                !owner.proxies.is_empty(),
                "{}: no collision massing",
                owner.stable_id
            );
            // A door stays open in the collision massing.
            for door in &owner.doors {
                let head = door.door + Vec3::Y * 0.4;
                for proxy in &owner.proxies {
                    let (sin, cos) = proxy.yaw_rad.sin_cos();
                    let d = head - proxy.center;
                    let local_x = d.x * cos - d.z * sin;
                    let local_z = d.x * sin + d.z * cos;
                    let inside = local_x.abs() <= proxy.half.x + 1e-3
                        && local_z.abs() <= proxy.half.z + 1e-3
                        && d.y.abs() <= proxy.half.y + 1e-3;
                    assert!(!inside, "{}: proxy seals the opening", door.id);
                }
            }
        }
    }
}

/// O1 census, pinned: the reviewer-facing before/after numbers.
///
/// R1 baseline (`dc8fe26`, generated chunks only):
///   `(4, 1)` 2268 high / 1100 HLOD, `(5, 1)` 2976 high / 1200 HLOD.
/// O1 replaces three legacy lots with the two slice owners.
#[test]
fn slice_census_is_pinned() {
    let slice = build();
    let plans = city_chunk_plans();
    let tris = |batches: &[ChunkBatch]| {
        batches
            .iter()
            .map(|batch| batch.mesh.indices.len() / 3)
            .sum::<usize>()
    };
    let expected: [(&str, usize, usize, usize, usize); 2] = [
        ("hk026:parcel:wan_chai:megablock_east", 764, 5204, 72, 40),
        ("hk026:parcel:wan_chai:workshop_east", 194, 3150, 84, 0),
    ];
    for (id, recipe, kit, decor, clipped) in expected {
        let owner = slice
            .owners
            .iter()
            .find(|owner| owner.stable_id == id)
            .unwrap_or_else(|| panic!("{id} missing"));
        assert_eq!(owner.high_tris(), recipe, "{id} recipe tris");
        assert_eq!(tris(&owner.frontage_batches), kit, "{id} kit tris");
        assert_eq!(tris(&owner.decor_batches), decor, "{id} decor tris");
        assert_eq!(owner.clipped_triangles, clipped, "{id} clipped recipe tris");
        assert_eq!(owner.doors.len(), 2, "{id} doors");
        // The shop apron crossed the build-to line by 1.10 m and is flush
        // with it after the clip.
        assert!(
            (owner.apron_before_m - 1.1).abs() <= 1e-3,
            "{id} apron {:.3}",
            owner.apron_before_m
        );
        assert!(owner.apron_after_m <= SLICE_INSIDE_EPS_M);
        // HLOD massing equals the collision massing in plan.
        assert_eq!(owner.massing_xz, owner.hlod_xz, "{id} HLOD prism");
    }
    let expected_chunks: [(i16, i16, usize, usize, usize, usize); 2] =
        [(4, 1, 8, 21_462, 1_090, 70), (5, 1, 7, 15_346, 1_052, 26)];
    for (cx, cz, lots, high, hlod, slice_hlod) in expected_chunks {
        let plan = plans
            .iter()
            .find(|plan| (plan.cx, plan.cz) == (cx, cz))
            .unwrap_or_else(|| panic!("chunk ({cx},{cz}) missing"));
        assert_eq!(plan.lot_count, lots, "({cx},{cz}) owners");
        assert_eq!(plan.mesh.high_tris(), high, "({cx},{cz}) high tris");
        assert_eq!(plan.mesh.hlod_tris(), hlod, "({cx},{cz}) HLOD tris");
        assert_eq!(
            slice.hlod_tris_in((cx, cz)),
            slice_hlod,
            "({cx},{cz}) slice HLOD tris"
        );
        assert!(
            (HLOD_MIN_TRIS..=HLOD_MAX_TRIS).contains(&plan.mesh.hlod_tris()),
            "({cx},{cz}) HLOD outside budget"
        );
    }
    // Measured reconciliation with the published v027.slice_build.v1 dump:
    // the chunk totals above are the whole chunk (11 and 14 lots), while the
    // dump counts only the two slice owners. Slice-owned geometry therefore
    // reads 7,181 / 2,287 here after the v0.3.1 facade-kit depth pass (the
    // v0.2.x baseline was 5,867 / 1,905). Both scopes stay authoritative for
    // their own totals; the kit tris above pin the added storey relief.
    assert_eq!(slice.high_tris_in((4, 1)), 7_181, "slice high tris (4,1)");
    assert_eq!(slice.high_tris_in((5, 1)), 2_287, "slice high tris (5,1)");
}

/// C2 wiring: the sampled section reaches the four existing road
/// submissions, and it only contributes triangles inside `(4, 1)`/`(5, 1)`.
#[test]
fn slice_section_meshes_reach_the_road_list_only_in_the_two_slice_chunks() {
    use std::collections::BTreeSet;

    let world = compile();
    let paths: Vec<super::super::street_net::LanePath> = world
        .road_lanes
        .iter()
        .enumerate()
        // C2 retires a lane only when every 2 m sample is city-owned; keep
        // the base list identical to the wired list on that rule.
        .filter(|(_, lane)| !crate::city_chunks::street_net::city::retires_lane(&lane.points))
        .map(|(index, lane)| super::super::street_net::LanePath {
            points: &lane.points,
            width_m: lane.width_m,
            elevated: lane.elevated(),
            surface_offset_m: 0.001 + (index % 8) as f32 * 0.0006,
        })
        .collect();
    let base = super::super::street_net::build_lane_meshes(&paths);
    let wired = crate::city_chunks::generated_road_meshes();
    let section = super::super::street_net::v027_slice_meshes();
    let city = crate::city_chunks::street_net::city::city_section_meshes();
    assert!(section.tri_count() > 0, "the section exported no mesh");

    fn per_chunk(mesh: &CpuMesh) -> BTreeMap<(i16, i16), usize> {
        let mut out = BTreeMap::new();
        for triangle in mesh.indices.chunks_exact(3) {
            let centroid = triangle
                .iter()
                .map(|index| Vec3::from(mesh.verts[*index as usize].pos))
                .sum::<Vec3>()
                / 3.0;
            *out.entry(chunk_of(centroid.x, centroid.z)).or_insert(0) += 1;
        }
        out
    }

    for (label, base_mesh, wired_mesh, section_mesh, city_mesh) in [
        (
            "asphalt",
            &base.asphalt,
            &wired.asphalt,
            &section.asphalt,
            &city.asphalt,
        ),
        (
            "paving",
            &base.paving,
            &wired.paving,
            &section.paving,
            &city.paving,
        ),
        ("curb", &base.curb, &wired.curb, &section.curb, &city.curb),
    ] {
        assert_eq!(
            wired_mesh.indices.len(),
            base_mesh.indices.len() + section_mesh.indices.len() + city_mesh.indices.len(),
            "{label}: the wiring added or dropped geometry"
        );
        let base_counts = per_chunk(base_mesh);
        let wired_counts = per_chunk(wired_mesh);
        let section_counts = per_chunk(section_mesh);
        let city_counts = per_chunk(city_mesh);
        let chunks: BTreeSet<(i16, i16)> = base_counts
            .keys()
            .chain(wired_counts.keys())
            .chain(section_counts.keys())
            .chain(city_counts.keys())
            .copied()
            .collect();
        for chunk in chunks {
            let added = wired_counts.get(&chunk).copied().unwrap_or(0) as i64
                - base_counts.get(&chunk).copied().unwrap_or(0) as i64;
            let expected = section_counts.get(&chunk).copied().unwrap_or(0) as i64
                + city_counts.get(&chunk).copied().unwrap_or(0) as i64;
            assert_eq!(added, expected, "{label} {chunk:?}");
            if !SLICE.contains(&chunk) {
                assert_eq!(
                    section_counts.get(&chunk).copied().unwrap_or(0),
                    0,
                    "{label}: the slice section leaked into {chunk:?}"
                );
            }
        }
    }

    // R5 and the +7 m walk link stay staged: the section publishes geometry
    // and routing but no released lane is ported or activated.
    let compiled = super::super::street_net::v027_slice();
    assert_eq!(compiled.chunks, SLICE);
    assert!(
        compiled
            .routing
            .iter()
            .filter(|edge| edge.id.contains("R5"))
            .all(|edge| edge.status == "staged"),
        "R5 must stay staged"
    );
    let link = compiled
        .routing
        .iter()
        .find(|edge| edge.level == super::super::street_net::SectionLevel::Terrace)
        .expect("the +7 m walk link is exported");
    assert_eq!(link.status, "staged", "the +7 m link must stay staged");
    assert_eq!(link.mode, "walk");
    assert!(
        !world.road_lanes.iter().any(|lane| lane.name.contains("R5")),
        "R5 must not be ported into the released lane list"
    );
    assert!(
        !compiled.minimap_polyline().is_empty(),
        "the section still exports its minimap polyline for later activation"
    );
}

/// The QA dump is the audit surface: byte-stable, and it has to agree with
/// the mesh that was actually emitted.
#[test]
fn slice_dump_is_reproducible_and_matches_the_emitted_mesh() {
    let first = slice_dump_json();
    let second = slice_dump_json();
    assert_eq!(first, second, "the dump must be byte-identical across runs");
    if std::env::var("GTCSA_REGEN_SLICE_DUMP").ok().as_deref() == Some("1") {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SLICE_DUMP_PATH);
        std::fs::create_dir_all(path.parent().expect("dump directory")).expect("mkdir");
        std::fs::write(&path, &first).expect("write slice dump");
    }
    let dump: serde_json::Value = serde_json::from_str(&first).expect("valid JSON");
    assert_eq!(dump["schema"], SLICE_DUMP_SCHEMA);
    assert!(
        !first.contains(env!("CARGO_MANIFEST_DIR")),
        "the dump must not carry an absolute path"
    );

    let slice = build();
    let owners = dump["owners"].as_array().expect("owners");
    assert_eq!(owners.len(), slice.owners.len());
    for (json, owner) in owners.iter().zip(&slice.owners) {
        assert_eq!(json["stable_id"], owner.stable_id);
        assert_eq!(
            json["triangles"]["recipe"].as_u64().unwrap() as usize,
            owner.high_tris()
        );
        assert_eq!(
            json["triangles"]["shop_band"].as_u64().unwrap() as usize,
            batch_tris(&owner.frontage_batches)
        );
        assert_eq!(
            json["triangles"]["decor"].as_u64().unwrap() as usize,
            batch_tris(&owner.decor_batches)
        );
        // Parcel area is the emitted polygon's own area.
        let parcel_area = json["parcel"]["area_m2"].as_f64().unwrap();
        assert!((parcel_area - polygon_area(&owner.polygon) as f64).abs() <= 1e-3);
        // The apron polygon is the convex hull of the emitted shop band.
        let apron_points: Vec<Vec2> = owner
            .frontage_batches
            .iter()
            .flat_map(|batch| {
                batch
                    .mesh
                    .verts
                    .iter()
                    .map(|vertex| Vec2::new(vertex.pos[0], vertex.pos[2]))
            })
            .collect();
        let apron_area = json["apron"]["area_m2"].as_f64().unwrap();
        assert!(
            (apron_area - polygon_area(&convex_hull(&apron_points)) as f64).abs() <= 1e-3,
            "{} apron area",
            owner.stable_id
        );
        // Every emitted walkable surface is listed with its own area.
        let surfaces = json["surfaces"].as_array().expect("surfaces");
        assert_eq!(surfaces.len(), owner.surfaces.len());
        for (json_surface, surface) in surfaces.iter().zip(&owner.surfaces) {
            assert_eq!(json_surface["role"], surface.role);
            let area = json_surface["area_m2"].as_f64().unwrap();
            assert!((area - surface.area_m2 as f64).abs() <= 1e-3);
        }
        // Every door resolves to a same-level walk, with the chunk named.
        let doors = json["doors"].as_array().expect("doors");
        assert_eq!(doors.len(), owner.doors.len());
        for (json_door, door) in doors.iter().zip(&owner.doors) {
            assert_eq!(json_door["same_level"], true, "{}", door.id);
            assert_eq!(json_door["chunk"][0], door.chunk.0 as i64);
            assert_eq!(json_door["chunk"][1], door.chunk.1 as i64);
            let chain = json_door["chain"].as_array().expect("chain");
            assert_eq!(chain.len(), 3);
            assert_eq!(chain[0]["step"], "door");
            assert_eq!(chain[1]["step"], "threshold");
            assert_eq!(chain[2]["step"], "sidewalk");
        }
    }
    let totals = &dump["totals"];
    assert_eq!(
        totals["doors"].as_u64().unwrap() as usize,
        slice
            .owners
            .iter()
            .map(|owner| owner.doors.len())
            .sum::<usize>()
    );
    assert_eq!(
        totals["section_triangles"].as_u64().unwrap() as usize,
        super::super::street_net::v027_slice_meshes().tri_count()
    );
    assert_eq!(dump["section"]["runs"].as_array().unwrap().len(), 3);
    for (index, chunk) in SLICE_CHUNKS.iter().enumerate() {
        assert_eq!(dump["chunks"][index]["chunk"][0], chunk.0 as i64);
        assert_eq!(
            dump["chunks"][index]["high_tris"].as_u64().unwrap() as usize,
            slice.high_tris_in(*chunk)
        );
    }
}

/// The committed capture is the artifact QA reads; keep it in lockstep with
/// the build.  Regenerate with `GTCSA_REGEN_SLICE_DUMP=1`.
#[test]
fn committed_slice_dump_matches_the_current_build() {
    let committed = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../captures/v027/slice/slice_build.json"
    ));
    assert_eq!(
        slice_dump_json(),
        committed,
        "captures/v027/slice/slice_build.json is stale; regenerate it with GTCSA_REGEN_SLICE_DUMP=1"
    );
}

#[test]
fn only_the_two_slice_chunks_change() {
    let slice = build();
    // Legacy owners are replaced by stable id, never overlaid.
    assert_eq!(slice.legacy_stable_ids.len(), 3);
    for id in ["v023/lot/4,1/0", "v024/lot/fill/4_1_5", "v023/lot/5,1/1"] {
        assert!(slice.is_legacy(id), "{id} is not replaced");
    }
    let plans = city_chunk_plans();
    assert_eq!(plans.len(), 56);
    let slice_plans: Vec<_> = plans
        .iter()
        .filter(|plan| SLICE.contains(&(plan.cx, plan.cz)))
        .collect();
    assert_eq!(slice_plans.len(), 2);
    for plan in &slice_plans {
        assert_eq!(
            plan.lot_count,
            if (plan.cx, plan.cz) == (4, 1) { 8 } else { 7 }
        );
    }
    assert!(plans.iter().all(|plan| !is_hero_chunk(plan.cx, plan.cz)));
    // No collision envelope is left on a replaced legacy parcel.
    let world = world();
    let mut legacy_centres = Vec::new();
    for chunk in SLICE {
        for lot in world.buildings_of(chunk) {
            if slice.is_legacy(&lot.stable_id) {
                legacy_centres.push(lot.center);
            }
        }
    }
    assert_eq!(legacy_centres.len(), 3);
    for collider in expansion_colliders() {
        if collider.kind != ExpansionColliderKind::Building {
            continue;
        }
        for centre in &legacy_centres {
            assert!(
                Vec2::new(collider.center.x, collider.center.z).distance(*centre) > 1.0,
                "a replaced legacy parcel still has a collider at {centre:?}"
            );
        }
    }
}
