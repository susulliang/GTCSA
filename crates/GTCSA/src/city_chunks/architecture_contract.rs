// v0.2.7 W0 ticket B — test-only contract prototype.
//
// This module is not a release path.  It exists to prove, in one place, the
// four values that `LotRow -> LotSpec` drops today: which footprint edge is the
// street frontage, the build-to distance, the support level, and the door
// socket.  It drives the existing `massing_proto` recipes from a
// `street_net::Street` frame instead of the release renderer's fixed +Z face
// (`archetypes.rs::chunk_storefront_signs`) and asserts that the simplified
// LOD keeps the same footprint and still publishes the door void.
//
// It is included by `massing_proto.rs` under `#[cfg(test)]` so no shared
// `city_chunks/mod.rs` registration is needed.
//
// Known prototype limits, documented rather than hidden:
// * `massing_proto::reserved_sidewalk` still requires a Z-facing street edge
//   (`massing_proto.rs:1931`), so `compile()` is exercised on axis-aligned
//   parcels only; `place()` itself is orientation-agnostic and is tested on a
//   rotated lot.
// * `massing_proto` proxies are axis-aligned bounds per band
//   (`massing_proto.rs:1649`), so a rotated parcel's proxy over-covers.  The
//   extraction has to publish the ring, not its AABB.

use glam::{Vec2, Vec3};

use crate::city_chunks::massing_proto::{
    DoorSocket, Mass, MassProxy, MassingKit, Parcel, ProtoLod, RecipeId, build_recipe,
};
use crate::city_chunks::street_net::{GradeKey, Street, StreetSpec, WalkSides};

const EPS_M: f32 = 0.03;

/// The street-facing contract of one parcel: everything the release
/// `LotSpec` (`archetypes.rs:822`) does not carry.
#[derive(Clone, Debug)]
pub struct FrontageRecord {
    pub lot_id: String,
    /// Footprint ring in world XZ, counter-clockwise.
    pub ring: [Vec2; 4],
    /// Ring edge index used as the frontage.
    pub edge: usize,
    /// Street station of the frontage midpoint.
    pub station_m: f32,
    /// Distance from the lane centreline to the wall plane (the build-to line).
    pub build_to_m: f32,
    /// World outward normal of the frontage edge, pointing at the lane.
    pub outward: Vec2,
    /// Footpath datum the ground floor stands on.
    pub support_y: f32,
    pub recipe: RecipeId,
    pub doors: Vec<DoorSocket>,
}

/// One parcel built at both review LODs from the same record.
pub struct CompiledFrontage {
    pub record: FrontageRecord,
    pub high: Mass,
    pub far: Mass,
}

/// Outward normal of a ring edge for a counter-clockwise XZ ring with +Y up.
fn outward_of(a: Vec2, b: Vec2) -> Vec2 {
    let dir = (b - a).normalize_or_zero();
    Vec2::new(dir.y, -dir.x)
}

/// Picks the footprint edge whose outward normal faces the nearest lane, and
/// reads the support level from that street's footpath.
///
/// `door_offsets_m` are metres from the frontage midpoint, matching
/// `DoorSocket::along_m`.
pub fn place(
    lot_id: &str,
    ring: [Vec2; 4],
    street: &Street,
    recipe: RecipeId,
    door_offsets_m: &[f32],
) -> Option<FrontageRecord> {
    let mut best: Option<(f32, usize, f32, Vec2)> = None;
    for edge in 0..ring.len() {
        let a = ring[edge];
        let b = ring[(edge + 1) % ring.len()];
        let mid = (a + b) * 0.5;
        let outward = outward_of(a, b);
        let (station, lateral) = street.project(mid);
        if !(street.start_station_m()..=street.end_station_m()).contains(&station) {
            continue;
        }
        let lane = Vec2::new(street.sample(station).pos.x, street.sample(station).pos.y);
        if outward.dot(lane - mid) <= 0.0 {
            continue;
        }
        let distance = lateral.abs();
        if best.is_none_or(|(best_distance, ..)| distance < best_distance) {
            best = Some((distance, edge, station, outward));
        }
    }
    let (build_to_m, edge, station_m, outward) = best?;
    Some(FrontageRecord {
        lot_id: lot_id.to_string(),
        ring,
        edge,
        station_m,
        build_to_m,
        outward,
        support_y: street.walk_height_at_station(station_m),
        recipe,
        doors: door_offsets_m
            .iter()
            .enumerate()
            .map(|(index, along)| DoorSocket {
                id: format!("{lot_id}/door/{index}"),
                along_m: *along,
                width_m: if index == 0 { 2.2 } else { 1.6 },
                height_m: 2.4,
            })
            .collect(),
    })
}

/// Builds the high and simplified review LOD for one record.
///
/// The ring is passed at its world XZ and `grade_y` lifts the kit to the
/// footpath datum, so the returned proxies and door voids are already in world
/// space.
pub fn compile(record: &FrontageRecord) -> Result<CompiledFrontage, String> {
    let mut kit = MassingKit::for_recipe(record.recipe);
    // The wall stands on the build-to line; the ring is the plot boundary 10 cm
    // outside it, which is the smallest setback the prototype kit accepts.
    kit.setback_m = 0.1;
    let parcel = Parcel {
        id: record.lot_id.clone(),
        polygon: record.ring.to_vec(),
        grade_y: record.support_y,
        street_dir: record.outward,
        doors: record.doors.clone(),
    };
    Ok(CompiledFrontage {
        record: record.clone(),
        high: build_recipe(&parcel, &kit, ProtoLod::High)?,
        far: build_recipe(&parcel, &kit, ProtoLod::Far)?,
    })
}

fn inside_proxy(point: Vec3, proxy: &MassProxy) -> bool {
    let (sin, cos) = proxy.yaw_rad.sin_cos();
    let d = Vec3::new(point.x - proxy.center.x, 0.0, point.z - proxy.center.z);
    let local_x = d.x * cos - d.z * sin;
    let local_z = d.x * sin + d.z * cos;
    local_x.abs() <= proxy.half.x + 1e-3
        && local_z.abs() <= proxy.half.z + 1e-3
        && (point.y - proxy.center.y).abs() <= proxy.half.y + 1e-3
}

fn door_clearance(mass: &Mass, point: Vec3) -> bool {
    !mass.proxies.iter().any(|proxy| inside_proxy(point, proxy))
}

/// Bounds of the collision massing, which is what must survive a LOD switch.
fn proxy_bounds(mass: &Mass) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for proxy in &mass.proxies {
        let (sin, cos) = proxy.yaw_rad.sin_cos();
        let extent = Vec3::new(
            proxy.half.x * cos.abs() + proxy.half.z * sin.abs(),
            proxy.half.y,
            proxy.half.x * sin.abs() + proxy.half.z * cos.abs(),
        );
        min = min.min(proxy.center - extent);
        max = max.max(proxy.center + extent);
    }
    (min, max)
}

fn street() -> Street {
    Street::new(StreetSpec {
        id: "w027/proto/street",
        label: "Prototype collector",
        points: &[(-40.0, 0.0), (40.0, 0.0)],
        half_carriageway_m: 6.0,
        walk_m: 2.4,
        bay_m: 2.0,
        walk_sides: WalkSides::Both,
        crossfall_pct: 0.0,
        trim_start_m: 0.0,
        trim_end_m: 0.0,
        grade: &[
            GradeKey {
                station_m: 0.0,
                height_m: 0.0,
            },
            GradeKey {
                station_m: 40.0,
                height_m: 2.0,
            },
            GradeKey {
                station_m: 80.0,
                height_m: 2.0,
            },
        ],
        dropped_crossings: &[],
        bridges: &[],
    })
}

fn ring(centre: Vec2, size: Vec2, yaw_rad: f32) -> [Vec2; 4] {
    let (sin, cos) = yaw_rad.sin_cos();
    let hx = size.x * 0.5;
    let hz = size.y * 0.5;
    [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]]
        .map(|[x, z]| Vec2::new(centre.x + x * cos - z * sin, centre.y + x * sin + z * cos))
}

#[test]
fn frontage_edge_faces_the_lane_instead_of_assumed_plus_z() {
    let street = street();
    // Both parcels sit north of an east-west lane.  With yaw = 0 the local +Z
    // shop face points away from the street; with yaw = 90° it runs parallel to
    // it.  In both cases the release renderer decorates +Z and the frontage is a
    // different edge.
    for (label, yaw_rad) in [("rear", 0.0_f32), ("side", std::f32::consts::FRAC_PI_2)] {
        let ring = ring(Vec2::new(0.0, 18.0), Vec2::new(24.0, 16.0), yaw_rad);
        let record = place(
            "proto/lot",
            ring,
            &street,
            RecipeId::CrescentPodium,
            &[-4.0, 0.0, 4.0],
        )
        .expect("a lane-facing edge exists");
        let local_plus_z = Vec2::new(-yaw_rad.sin(), yaw_rad.cos());
        assert!(
            record.outward.dot(local_plus_z) < 0.1,
            "{label}: the chosen frontage is still the assumed +Z face, outward {:?}",
            record.outward
        );
        let mid = (ring[record.edge] + ring[(record.edge + 1) % 4]) * 0.5;
        assert!(
            record.outward.dot(Vec2::ZERO - mid) > 0.0,
            "{label}: outward normal does not point at the lane"
        );
        assert!(record.build_to_m >= 5.0 && record.build_to_m < 20.0);
    }
}

#[test]
fn support_level_is_the_footpath_datum_not_zero() {
    let street = street();
    let record = place(
        "proto/support",
        ring(Vec2::new(0.0, 18.0), Vec2::new(24.0, 16.0), 0.0),
        &street,
        RecipeId::CrescentPodium,
        &[-4.0, 0.0, 4.0],
    )
    .expect("lane-facing parcel");
    // The prototype grade is 2.0 m at the frontage; the footpath adds the curb.
    let walk = street.walk_height_at_station(record.station_m);
    assert!((record.support_y - walk).abs() < 1e-4);
    assert!(
        (record.support_y - 2.12).abs() < 1e-3,
        "got {}",
        record.support_y
    );

    let built = compile(&record).expect("recipe compiles");
    for batch in &built.high.batches {
        let min_y = batch
            .mesh
            .verts
            .iter()
            .map(|vertex| vertex.pos[1])
            .fold(f32::MAX, f32::min);
        assert!(
            min_y >= record.support_y - EPS_M,
            "{} starts {:.2} m below the footpath",
            batch.material.id(),
            record.support_y - min_y
        );
    }
    for void in &built.high.door_voids {
        assert!(
            (void.center.y - void.half.y - record.support_y).abs() < EPS_M,
            "door void bottom is not on the support level"
        );
    }
}

#[test]
fn record_keeps_doors_when_the_simplified_band_closes_them() {
    let street = street();
    let record = place(
        "proto/doors",
        ring(Vec2::new(0.0, 18.0), Vec2::new(24.0, 16.0), 0.0),
        &street,
        RecipeId::RecessedServiceBase,
        &[-5.0, 0.0, 5.0],
    )
    .expect("lane-facing parcel");
    let built = compile(&record).expect("recipe compiles");
    assert_eq!(built.record.doors.len(), 3, "the contract lost a door");
    assert_eq!(
        built.high.door_voids.len(),
        built.record.doors.len(),
        "the review LOD dropped a door it was given"
    );
    for void in &built.high.door_voids {
        let mut probe = void.center;
        probe.y = void.center.y + void.half.y - 0.3;
        assert!(
            door_clearance(&built.high, probe),
            "high LOD proxy seals the door at {probe:?}"
        );
    }
    // Pinned current behaviour, not an endorsement: `recessed_ground_band`
    // returns a flat closing plane at `Far` (`massing_proto.rs:1194-1210`), so the
    // simplified band publishes no door void.  Physics and QA must therefore read
    // the record's sockets, not the LOD mesh; the extraction republishes void
    // shells at `Far` and this assertion will flip with it.
    assert!(built.far.door_voids.is_empty());
}

#[test]
fn simplified_lod_keeps_the_physics_massing() {
    let street = street();
    let record = place(
        "proto/lod",
        ring(Vec2::new(0.0, 18.0), Vec2::new(24.0, 16.0), 0.0),
        &street,
        RecipeId::PerforatedMegablock,
        &[-4.0, 4.0],
    )
    .expect("lane-facing parcel");
    let built = compile(&record).expect("recipe compiles");
    let (high_min, high_max) = proxy_bounds(&built.high);
    let (far_min, far_max) = proxy_bounds(&built.far);
    assert!((high_min.x - far_min.x).abs() < 0.05);
    assert!((high_max.x - far_max.x).abs() < 0.05);
    assert!((high_min.z - far_min.z).abs() < 0.05);
    assert!((high_max.z - far_max.z).abs() < 0.05);
    assert!(
        built.far.triangles() < built.high.triangles(),
        "the simplified LOD must actually simplify"
    );
    assert!(
        !built.far.proxies.is_empty(),
        "physics must exist at the simplified LOD"
    );
}
