//! City-scale geography for the v0.2.3 `hk_downtown` map (workstream C1).
//!
//! [`city_metamap`] embeds `assets/maps/hk_downtown/metamap.json` at compile
//! time, so the geography layer is available to C2 (chunk meshing) and phase G
//! (integration) from any working directory, and a broken document fails the
//! build instead of the runtime.
//!
//! Two envelopes coexist on purpose:
//!
//! * [`HERO_ENVELOPE_MIN`] / [`HERO_ENVELOPE_MAX`] — the four `128 m` chunks the
//!   v0.2.2 Central block owns.  Nothing authored there moves; the city document
//!   copies its 60 nodes, 82 lanes, 4 intersections and 3 parked spawns verbatim.
//! * [`CITY_BOUNDS_MIN`] / [`CITY_BOUNDS_MAX`] — the `1,280 m x 768 m` city the
//!   C2 chunk builder and phase G stream.  `PLAYABLE_BOUNDS_MIN/MAX` in
//!   `map_hk_v022_gta_anchors.rs` stay untouched and keep governing the hero
//!   block's gameplay; the city bound is the larger, separate envelope.
//!
//! The anchor-preservation proof lives in this module's tests: every v0.2.1
//! extraction / high-value-loot anchor and every v0.2.2 GTA anchor still
//! resolves through its public lookup and lies inside the city, and the hero
//! block's rows are byte-identical to the fixture the v0.2.2 build shipped.

#![allow(dead_code)]

use glam::Vec3;

use crate::metamap::schema::{CityMetaMap, DistrictId, MetaChunk, ParkedVehicleSpawn};

/// Streaming chunk edge length in metres (workstream B contract).
pub const CITY_CHUNK_SIZE_M: f32 = 128.0;
/// Chunk columns east-west (`10 x 128 m = 1,280 m`).
pub const CITY_CHUNKS_X: i16 = 10;
/// Chunk rows north-south (`6 x 128 m = 768 m`).
pub const CITY_CHUNKS_Z: i16 = 6;
/// Playable city width in metres.
pub const CITY_SIZE_X_M: f32 = 1_280.0;
/// Playable city depth in metres.
pub const CITY_SIZE_Z_M: f32 = 768.0;

/// South-west (minimum) corner of the city envelope.  `y` leaves headroom below
/// street level for the harbour quay.
pub const CITY_BOUNDS_MIN: Vec3 = Vec3::new(-384.0, -8.0, -256.0);
/// North-east (maximum) corner of the city envelope.  `y = 320 m` covers the
/// tallest Hong Kong Central towers so mesh culling never clips a facade.
pub const CITY_BOUNDS_MAX: Vec3 = Vec3::new(896.0, 320.0, 512.0);

/// Hero envelope (the four v0.2.2 chunks); kept byte-identical to the shipped
/// block, never rescoped by the city expansion.
pub const HERO_ENVELOPE_MIN: Vec3 = Vec3::new(-128.0, 0.0, -128.0);
/// Hero envelope maximum corner.
pub const HERO_ENVELOPE_MAX: Vec3 = Vec3::new(128.0, 20.0, 128.0);

/// The committed city document.
const CITY_DOCUMENT: &str = include_str!("../../../../assets/maps/hk_downtown/metamap.json");

/// Parsed city metamap, validated once.
pub fn city_metamap() -> &'static CityMetaMap {
    static CITY: std::sync::OnceLock<CityMetaMap> = std::sync::OnceLock::new();
    CITY.get_or_init(|| {
        let map = CityMetaMap::from_json_str(CITY_DOCUMENT)
            .expect("assets/maps/hk_downtown/metamap.json must stay schema-valid");
        map
    })
}

/// The committed document text (diagnostics / tooling round-trips).
pub fn city_document_json() -> &'static str {
    CITY_DOCUMENT
}

/// True when `pos` lies inside the city envelope handed to C2 / phase G.
pub fn city_bounds_contain(pos: Vec3) -> bool {
    pos.x >= CITY_BOUNDS_MIN.x
        && pos.x <= CITY_BOUNDS_MAX.x
        && pos.y >= CITY_BOUNDS_MIN.y
        && pos.y <= CITY_BOUNDS_MAX.y
        && pos.z >= CITY_BOUNDS_MIN.z
        && pos.z <= CITY_BOUNDS_MAX.z
}

/// True when `pos` lies inside the frozen v0.2.2 Central hero envelope.
pub fn hero_envelope_contains(pos: Vec3) -> bool {
    pos.x >= HERO_ENVELOPE_MIN.x
        && pos.x <= HERO_ENVELOPE_MAX.x
        && pos.z >= HERO_ENVELOPE_MIN.z
        && pos.z <= HERO_ENVELOPE_MAX.z
}

/// Chunk column / row indices the city covers (`cx`, `cz` inclusive ranges).
pub fn city_chunk_range() -> (std::ops::RangeInclusive<i16>, std::ops::RangeInclusive<i16>) {
    (
        (CITY_BOUNDS_MIN.x / CITY_CHUNK_SIZE_M) as i16
            ..=(CITY_BOUNDS_MAX.x / CITY_CHUNK_SIZE_M) as i16 - 1,
        (CITY_BOUNDS_MIN.z / CITY_CHUNK_SIZE_M) as i16
            ..=(CITY_BOUNDS_MAX.z / CITY_CHUNK_SIZE_M) as i16 - 1,
    )
}

/// Streaming chunk containing `pos`, when the city authors one.
pub fn city_chunk_at(pos: Vec3) -> Option<&'static MetaChunk> {
    city_metamap().chunk_of(pos)
}

/// District the chunk at `pos` belongs to.
pub fn city_district_at(pos: Vec3) -> Option<DistrictId> {
    city_chunk_at(pos).map(|chunk| chunk.district)
}

/// Parked-vehicle anchors inside one chunk (workstream E fills them).
pub fn parked_spawns_in_chunk(
    cx: i16,
    cz: i16,
) -> impl Iterator<Item = &'static ParkedVehicleSpawn> {
    city_metamap().parked_vehicles.iter().filter(move |spawn| {
        let chunk = crate::metamap::schema::ChunkCoord::from_position(spawn.position());
        chunk.cx == cx && chunk.cz == cz
    })
}

/// How far the stitched ground reaches into the authored playable block.
///
/// The plates stop inside the playable rectangle by this much, so the seam can
/// never open a sliver: the authored roads and the generated paving overlap for
/// two metres and the player walks across without a step or a hole.
pub const GROUND_STITCH_OVERLAP_M: f32 = 2.0;

/// Ground plates that stitch the generated city to the authored hero block.
///
/// Returned as `(center, half)` boxes whose **top face sits at `y = 0`**, so the
/// player and vehicles stand at street level exactly like inside the hero.  The
/// four rectangles tile the whole city envelope except the authored playable
/// rectangle, which the plates enter by [`GROUND_STITCH_OVERLAP_M`] only; the
/// authored `map_hk_cyberpunk` geometry, anchors and collision never move.
pub fn city_ground_rects() -> [(Vec3, Vec3); 4] {
    let half_y = 0.5;
    let center_y = -half_y;
    let min = CITY_BOUNDS_MIN;
    let max = CITY_BOUNDS_MAX;
    let play_min = crate::map_hk_cyberpunk::PLAYABLE_BOUNDS_MIN;
    let play_max = crate::map_hk_cyberpunk::PLAYABLE_BOUNDS_MAX;
    // Shrink the hole by the stitch width so the plates slide *into* the
    // authored block instead of butting against it: the seam then has two metres
    // of shared floor and cannot crack open.
    let inner_min = Vec3::new(
        play_min.x + GROUND_STITCH_OVERLAP_M,
        0.0,
        play_min.z + GROUND_STITCH_OVERLAP_M,
    );
    let inner_max = Vec3::new(
        play_max.x - GROUND_STITCH_OVERLAP_M,
        0.0,
        play_max.z - GROUND_STITCH_OVERLAP_M,
    );
    let half_x = (max.x - min.x) * 0.5;
    let inner_half_z = (inner_max.z - inner_min.z) * 0.5;
    [
        // South strip (below the hero block).
        (
            Vec3::new((min.x + max.x) * 0.5, center_y, (min.z + inner_min.z) * 0.5),
            Vec3::new(half_x, half_y, (inner_min.z - min.z) * 0.5),
        ),
        // North strip (above the hero block).
        (
            Vec3::new((min.x + max.x) * 0.5, center_y, (inner_max.z + max.z) * 0.5),
            Vec3::new(half_x, half_y, (max.z - inner_max.z) * 0.5),
        ),
        // West strip, hero row only.
        (
            Vec3::new(
                (min.x + inner_min.x) * 0.5,
                center_y,
                (inner_min.z + inner_max.z) * 0.5,
            ),
            Vec3::new((inner_min.x - min.x) * 0.5, half_y, inner_half_z),
        ),
        // East strip, hero row only.
        (
            Vec3::new(
                (inner_max.x + max.x) * 0.5,
                center_y,
                (inner_min.z + inner_max.z) * 0.5,
            ),
            Vec3::new((max.x - inner_max.x) * 0.5, half_y, inner_half_z),
        ),
    ]
}

/// Collider height at `(x, z)` for the stitched ground, or `None` when the
/// authored playable block owns that spot.
pub fn city_ground_height_at(x: f32, z: f32) -> Option<f32> {
    for (center, half) in city_ground_rects() {
        if x >= center.x - half.x
            && x <= center.x + half.x
            && z >= center.z - half.z
            && z <= center.z + half.z
        {
            return Some(center.y + half.y);
        }
    }
    None
}

/// One-line census for the boot log / phase report.
pub fn city_summary() -> String {
    let stats = city_metamap().stats();
    format!(
        "hk_downtown v{} {:.0}x{:.0}m chunks={}x{} nodes={} lanes={} length={:.0}m intersections={} parked={}",
        stats.schema_version,
        CITY_SIZE_X_M,
        CITY_SIZE_Z_M,
        CITY_CHUNKS_X,
        CITY_CHUNKS_Z,
        stats.nodes,
        stats.lanes,
        stats.lane_length_m,
        stats.intersections,
        stats.parked_vehicles,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_hk_cyberpunk::{
        AnchorKind, EXTRACTION_ANCHORS, EventKind, GTA_ANCHOR_COUNT, HIGH_VALUE_LOOT_ANCHORS,
        PLAYABLE_BOUNDS_MAX, PLAYABLE_BOUNDS_MIN, all_anchors, anchor_by_id, anchor_counts,
        cash_route_waypoints, event_areas, extraction_anchor, fixers, loot_anchor, mission_anchors,
        security_device, stores,
    };
    use crate::metamap::schema::{
        CHUNK_SIZE_M, CITY_SCHEMA_VERSION, LaneKindTag, RoadClass, central_v022_fixture,
    };

    #[test]
    fn city_document_is_a_contiguous_ten_by_six_chunk_grid() {
        let map = city_metamap();
        map.validate()
            .expect("city document must stay schema-valid");
        assert_eq!(map.schema_version, CITY_SCHEMA_VERSION);
        assert_eq!(map.chunk_size_m, CHUNK_SIZE_M);
        assert_eq!(map.chunks.len() as i16, CITY_CHUNKS_X * CITY_CHUNKS_Z);
        assert_eq!(CITY_SIZE_X_M, CITY_CHUNKS_X as f32 * CHUNK_SIZE_M);
        assert_eq!(CITY_SIZE_Z_M, CITY_CHUNKS_Z as f32 * CHUNK_SIZE_M);

        let (cx, cz) = city_chunk_range();
        for x in cx {
            for z in cz.clone() {
                let chunk = map
                    .chunk(crate::metamap::schema::ChunkCoord::new(x, z))
                    .unwrap_or_else(|| panic!("missing chunk ({x}, {z})"));
                let terraces = (-1..=0).contains(&x) && z >= 2;
                assert!(
                    chunk.lane_count > 0 || terraces,
                    "chunk ({x}, {z}) has no lanes"
                );
                if terraces {
                    assert_eq!(chunk.district, DistrictId::MidLevels);
                }
            }
        }
        // Every lane lives inside the city envelope.
        for lane in &map.lanes {
            for node in [lane.from_node, lane.to_node] {
                let pos = map.node_position(node).expect("lane endpoint resolves");
                assert!(
                    city_bounds_contain(pos),
                    "lane {} endpoint {pos:?} escapes the city envelope",
                    lane.id
                );
            }
        }
        assert!(
            map.lanes.len() > 600,
            "city lane census {}",
            map.lanes.len()
        );
        assert!(
            map.nodes.len() > 400,
            "city node census {}",
            map.nodes.len()
        );
        assert!(map.intersections.len() >= 44);
        assert!(map.parked_vehicles.len() >= 80);
        assert!(map.stats().lane_length_m > 20_000.0);
    }

    #[test]
    fn hero_block_rows_are_byte_identical_to_the_shipped_fixture() {
        let fixture = central_v022_fixture();
        let city = city_metamap();
        assert_eq!(
            city.nodes[..fixture.nodes.len()],
            fixture.nodes[..],
            "v0.2.2 hero nodes moved or changed"
        );
        assert_eq!(
            city.lanes[..fixture.lanes.len()],
            fixture.lanes[..],
            "v0.2.2 hero lanes moved or changed"
        );
        assert_eq!(
            city.intersections[..fixture.intersections.len()],
            fixture.intersections[..],
            "v0.2.2 hero intersections changed"
        );
        // v0.2.4 E added the stable `slot_id` identity to every parked slot, so
        // compare the authored hero columns rather than the new bookkeeping.
        let hero_parked = &city.parked_vehicles[..fixture.parked_vehicles.len()];
        assert_eq!(
            hero_parked
                .iter()
                .map(|slot| (slot.pos, slot.yaw_rad, slot.allowed_archetypes.clone()))
                .collect::<Vec<_>>(),
            fixture
                .parked_vehicles
                .iter()
                .map(|slot| (slot.pos, slot.yaw_rad, slot.allowed_archetypes.clone()))
                .collect::<Vec<_>>(),
            "v0.2.2 hero parked spawns changed"
        );
        let ids: std::collections::BTreeSet<_> = city
            .parked_vehicles
            .iter()
            .filter_map(|slot| slot.slot_id.clone())
            .collect();
        assert_eq!(
            ids.len(),
            city.parked_vehicles.len(),
            "every parked slot carries a unique stable slot_id"
        );
        // The district/lane census of the four hero chunks is re-derived, but the
        // chunks stay authored as Central and own no generated building lots.
        for coord in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
            let chunk = city
                .chunk(crate::metamap::schema::ChunkCoord::new(coord.0, coord.1))
                .expect("hero chunk exists");
            assert_eq!(chunk.district, DistrictId::Central);
            assert_eq!(chunk.building_lots, 0, "hero chunks own no generated lots");
            assert!(chunk.lane_count > 0);
        }
        // The authored cash-route / fixer / MTR stop labels survive the merge.
        for label in [
            "cash_route_tram_depot_gate",
            "cash_route_armored_pickup",
            "cash_route_tram_stop_transfer",
            "cash_route_market_curve",
            "cash_route_east_switch",
            "cash_route_final_drop",
            "fixer_big_fai",
            "exfil_mtr_emergency_exit",
            "tram_stop_island",
        ] {
            assert!(city.stop_lane(label).is_some(), "stop label {label} lost");
        }
    }

    #[test]
    fn v021_extraction_and_loot_anchors_resolve_inside_the_city() {
        for anchor in EXTRACTION_ANCHORS
            .iter()
            .chain(HIGH_VALUE_LOOT_ANCHORS.iter())
        {
            let resolved = extraction_anchor(anchor.id)
                .or_else(|| loot_anchor(anchor.id))
                .unwrap_or_else(|| panic!("{} no longer resolves", anchor.id));
            assert_eq!(resolved.pos, anchor.pos, "{} moved", anchor.id);
            assert!(resolved.radius > 0.0);
            assert!(
                city_bounds_contain(anchor.pos),
                "{} at {:?} is outside the city envelope",
                anchor.id,
                anchor.pos
            );
            let chunk = city_chunk_at(anchor.pos)
                .unwrap_or_else(|| panic!("{} has no city chunk", anchor.id));
            assert!(chunk.lane_count > 0, "{} chunk has no roads", anchor.id);
        }
        assert_eq!(EXTRACTION_ANCHORS.len(), 3);
        assert_eq!(HIGH_VALUE_LOOT_ANCHORS.len(), 8);
        assert!(
            EXTRACTION_ANCHORS
                .iter()
                .all(|anchor| anchor.kind == AnchorKind::Extraction)
        );
    }

    #[test]
    fn v022_gta_anchors_resolve_inside_the_city() {
        let counts = anchor_counts();
        assert_eq!(counts.total(), GTA_ANCHOR_COUNT);
        assert_eq!(counts.storefronts, 5);
        assert_eq!(counts.store_registers, 5);
        assert_eq!(counts.store_safes, 5);
        assert_eq!(counts.fixers, 4);
        assert_eq!(counts.cctv, 6);
        assert_eq!(counts.neon_security_boxes, 5);
        assert_eq!(counts.breaker_boxes, 4);
        assert_eq!(counts.bribe_terminals, 3);
        assert_eq!(counts.cash_route_waypoints, 6);
        assert_eq!(counts.mission_anchors, 11);
        assert_eq!(counts.event_areas, 3);

        assert_eq!(stores().len(), 5);
        assert_eq!(fixers().len(), 4);
        assert_eq!(cash_route_waypoints().len(), 6);
        assert_eq!(mission_anchors().len(), 11);
        assert_eq!(event_areas().len(), 3);
        assert_eq!(all_anchors().count(), GTA_ANCHOR_COUNT);
        assert!(security_device("cctv_lkf_lane").is_some());

        for anchor in all_anchors() {
            let resolved = anchor_by_id(anchor.id)
                .unwrap_or_else(|| panic!("{} no longer resolves", anchor.id));
            assert_eq!(resolved.pos, anchor.pos, "{} moved", anchor.id);
            assert!(
                city_bounds_contain(anchor.pos),
                "{} at {:?} is outside the city envelope",
                anchor.id,
                anchor.pos
            );
            assert!(
                city_chunk_at(anchor.pos).is_some(),
                "{} has no city chunk",
                anchor.id
            );
        }
        for area in event_areas() {
            assert!(
                city_bounds_contain(area.min()),
                "{} min escapes",
                area.anchor.id
            );
            assert!(
                city_bounds_contain(area.max()),
                "{} max escapes",
                area.anchor.id
            );
            assert!(area.event == EventKind::TurfWar || area.event == EventKind::VipCashDrop);
        }
    }

    #[test]
    fn hero_playable_bounds_are_untouched_and_smaller_than_the_city() {
        assert_eq!(PLAYABLE_BOUNDS_MIN, Vec3::new(-94.0, 0.0, -112.0));
        assert_eq!(PLAYABLE_BOUNDS_MAX, Vec3::new(72.0, 20.0, 56.0));
        assert!(CITY_BOUNDS_MIN.x < PLAYABLE_BOUNDS_MIN.x);
        assert!(CITY_BOUNDS_MIN.z < PLAYABLE_BOUNDS_MIN.z);
        assert!(CITY_BOUNDS_MAX.x > PLAYABLE_BOUNDS_MAX.x);
        assert!(CITY_BOUNDS_MAX.z > PLAYABLE_BOUNDS_MAX.z);
        assert!(hero_envelope_contains(PLAYABLE_BOUNDS_MIN));
        assert!(hero_envelope_contains(Vec3::new(
            PLAYABLE_BOUNDS_MAX.x,
            0.0,
            PLAYABLE_BOUNDS_MAX.z
        )));
        assert!(city_bounds_contain(HERO_ENVELOPE_MIN));
        assert!(city_bounds_contain(HERO_ENVELOPE_MAX));
        assert!(!city_bounds_contain(Vec3::new(1_200.0, 0.0, 0.0)));
    }

    #[test]
    fn city_publishes_every_road_class_lane_tag_and_signal_cycle() {
        let map = city_metamap();
        for class in [
            RoadClass::WaterfrontHighway,
            RoadClass::TramArterial,
            RoadClass::UrbanMain,
            RoadClass::SideStreet,
            RoadClass::SteepAlley,
            RoadClass::ElevatedFlyover,
        ] {
            assert!(
                map.lanes.iter().any(|lane| lane.class == class),
                "road class {} missing from the city",
                class.label()
            );
        }
        for kind in [
            LaneKindTag::Road,
            LaneKindTag::Tram,
            LaneKindTag::Service,
            LaneKindTag::Junction,
        ] {
            assert!(
                map.lanes.iter().any(|lane| lane.lane_kind == kind),
                "lane kind {} missing from the city",
                kind.label()
            );
        }
        assert!(map.lanes.iter().any(|lane| lane.two_way));
        assert!(map.lanes.iter().any(|lane| lane.stop_label.is_some()));
        assert!(map.lanes.iter().any(|lane| lane.is_tram_track));

        let mut cycles: Vec<f32> = map
            .intersections
            .iter()
            .filter(|intersection| intersection.has_traffic_light)
            .map(|intersection| intersection.cycle_secs)
            .collect();
        cycles.sort_by(f32::total_cmp);
        cycles.dedup();
        assert!(
            cycles.len() >= 4,
            "expected several signal cycles, got {cycles:?}"
        );
        assert!(cycles.iter().all(|cycle| (30.0..=90.0).contains(cycle)));

        for intersection in &map.intersections {
            assert!(intersection.radius_m > 0.0);
            assert!(
                !intersection.incoming_lanes.is_empty() || !intersection.outgoing_lanes.is_empty()
            );
            for lane in intersection
                .incoming_lanes
                .iter()
                .chain(intersection.outgoing_lanes.iter())
            {
                assert!(
                    map.lane(*lane).is_some(),
                    "intersection lane {lane} dangles"
                );
            }
        }
    }

    #[test]
    fn city_streets_use_the_osm_reference_names() {
        let map = city_metamap();
        for name in [
            "Connaught Road West",
            "Connaught Road Central",
            "Harcourt Road",
            "Gloucester Road",
            "Des Voeux Road West",
            "Des Voeux Road Central",
            "Hennessy Road",
            "Queensway",
            "Johnston Road",
            "Hollywood Road",
            "Caine Road",
            "Rumsey Street",
            "Wyndham Street",
            "Murray Road",
            "Fleming Road",
            "Pottinger Street",
        ] {
            assert!(
                map.lanes.iter().any(|lane| lane.street_name == name),
                "street {name} is missing from the city"
            );
        }
        assert!(
            map.lanes
                .iter()
                .any(|lane| lane.street_name == "Rumsey Street Flyover")
        );
    }

    #[test]
    fn city_chunk_lookups_serve_the_streaming_layer() {
        let origin = city_chunk_at(Vec3::new(0.0, 0.1, 0.0)).expect("hero chunk");
        assert_eq!(origin.district, DistrictId::Central);
        assert_eq!(
            city_district_at(Vec3::new(-300.0, 0.1, -200.0)),
            Some(DistrictId::SheungWan)
        );
        assert_eq!(
            city_district_at(Vec3::new(800.0, 0.1, -20.0)),
            Some(DistrictId::WanChai)
        );
        assert_eq!(
            city_district_at(Vec3::new(220.0, 0.1, 100.0)),
            Some(DistrictId::Admiralty)
        );
        assert_eq!(
            city_district_at(Vec3::new(0.0, 0.1, 420.0)),
            Some(DistrictId::MidLevels)
        );
        assert!(city_chunk_at(Vec3::new(0.0, 0.0, -400.0)).is_none());
        let spawns: Vec<_> = parked_spawns_in_chunk(0, 0).collect();
        assert!(
            !spawns.is_empty(),
            "hero chunk should keep its parked anchors"
        );
        assert!(city_summary().contains("hk_downtown"));
    }
}
