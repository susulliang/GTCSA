//! GTCSA adapter: bakes the committed city metamap, the C2 building lots and the
//! gameplay anchors into the neutral [`MinimapData`] the renderer consumes.
//!
//! `engine_render::minimap` deliberately knows nothing about GTCSA's schema, so
//! this file is the single translation layer: lane polylines become roads,
//! lot AABBs become building footprints, chunks become district shading and
//! extraction / mission / fixer anchors become static markers.

use crate::city_chunks::district_plan as plan;
use crate::metamap::schema::{
    CityMetaMap, DistrictId, LaneKindTag, RoadClass, sampled_station_table,
};
use engine_core::Aabb;
use engine_render::{
    MinimapBounds, MinimapBuilding, MinimapData, MinimapDistrict, MinimapMarker, MinimapMarkerKind,
    MinimapProjection, MinimapRoad, MinimapRoadClass,
};
use glam::{Vec2, Vec3};

/// One district footprint handed to the adapter by the map layer.
#[derive(Clone, Debug, PartialEq)]
pub struct DistrictPolygon {
    pub name: String,
    pub tint: [f32; 4],
    pub polygon: Vec<Vec2>,
}

/// One static map marker (extraction, mission or point of interest).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapMarker {
    pub pos: Vec3,
    pub kind: MinimapMarkerKind,
}

/// Maps a metamap road class onto the minimap palette.
pub const fn road_class(class: RoadClass) -> MinimapRoadClass {
    match class {
        RoadClass::WaterfrontHighway => MinimapRoadClass::Highway,
        RoadClass::TramArterial => MinimapRoadClass::Arterial,
        RoadClass::UrbanMain => MinimapRoadClass::UrbanMain,
        RoadClass::SideStreet => MinimapRoadClass::SideStreet,
        RoadClass::SteepAlley => MinimapRoadClass::Alley,
        RoadClass::ElevatedFlyover => MinimapRoadClass::Flyover,
    }
}

/// Stable tint per district so the full map reads like the C1 zoning.
///
/// v0.2.9: a lookup table, not a `match` over a closed enum. The eight shipped
/// tints are unchanged; the walled-city districts added by the expansion sit
/// alongside them, and an unlisted id falls back to neutral grey instead of
/// failing to compile or panicking.
pub fn district_tint(district: DistrictId) -> [f32; 4] {
    const TINTS: &[(&str, [f32; 4])] = &[
        ("sheung_wan", [0.16, 0.13, 0.11, 0.55]),
        ("central", [0.10, 0.15, 0.22, 0.55]),
        ("admiralty", [0.10, 0.20, 0.16, 0.55]),
        ("wan_chai", [0.22, 0.11, 0.16, 0.55]),
        ("mid_levels", [0.18, 0.17, 0.10, 0.55]),
        ("jiefangbei", [0.20, 0.16, 0.10, 0.55]),
        ("hongyadong", [0.24, 0.14, 0.09, 0.55]),
        ("jialing_riverside", [0.09, 0.16, 0.18, 0.55]),
        ("chaotianmen", [0.30, 0.38, 0.42, 0.80]),
        ("dongshuimen", [0.26, 0.34, 0.40, 0.80]),
        ("taipingmen", [0.40, 0.27, 0.24, 0.80]),
        ("nanjimen", [0.38, 0.29, 0.25, 0.80]),
        ("jiaochangkou", [0.34, 0.34, 0.23, 0.80]),
        ("tongyuanmen", [0.27, 0.32, 0.27, 0.80]),
    ];
    TINTS
        .iter()
        .find(|(id, _)| *id == district.wire_id())
        .map_or([0.12, 0.12, 0.12, 0.55], |(_, tint)| *tint)
}

/// Upper-case district label used by the minimap legend.
pub fn district_label(district: DistrictId) -> &'static str {
    const LABELS: &[(&str, &str)] = &[
        ("sheung_wan", "SHEUNG WAN"),
        ("central", "CENTRAL"),
        ("admiralty", "ADMIRALTY"),
        ("wan_chai", "WAN CHAI"),
        ("mid_levels", "MID-LEVELS"),
        ("jiefangbei", "JIEFANGBEI"),
        ("hongyadong", "HONGYADONG"),
        ("jialing_riverside", "JIALING RIVERSIDE"),
        ("chaotianmen", "CHAOTIANMEN"),
        ("dongshuimen", "DONGSHUIMEN"),
        ("taipingmen", "TAIPINGMEN"),
        ("nanjimen", "NANJIMEN"),
        ("jiaochangkou", "JIAOCHANGKOU"),
        ("tongyuanmen", "TONGYUANMEN"),
    ];
    LABELS
        .iter()
        .find(|(id, _)| *id == district.wire_id())
        .map_or("CITY", |(_, label)| *label)
}

/// Footprint rectangle for an axis-aligned building box, in world XZ.
pub fn aabb_footprint(bounds: Aabb) -> Vec<Vec2> {
    vec![
        Vec2::new(bounds.min.x, bounds.min.z),
        Vec2::new(bounds.max.x, bounds.min.z),
        Vec2::new(bounds.max.x, bounds.max.z),
        Vec2::new(bounds.min.x, bounds.max.z),
    ]
}

/// Chunk rectangles grouped by district, so the full map shows the five C1
/// districts without a hand-authored polygon file.
/// Compatibility adapter: the CPU tests still exercise the centimetre-exact
/// AABB/rectangle path; the shipped minimap now builds through
/// [`build_compiled_minimap`].
#[allow(dead_code)]
pub fn city_district_polygons(map: &CityMetaMap) -> Vec<DistrictPolygon> {
    let size = map.chunk_size_m.max(1.0);
    map.chunks
        .iter()
        .map(|chunk| {
            let origin = chunk.coord.origin();
            let (x, z) = (origin.x, origin.z);
            DistrictPolygon {
                name: district_label(chunk.district).to_string(),
                tint: district_tint(chunk.district),
                polygon: vec![
                    Vec2::new(x, z),
                    Vec2::new(x + size, z),
                    Vec2::new(x + size, z + size),
                    Vec2::new(x, z + size),
                ],
            }
        })
        .collect()
}

/// Builds the minimap document from the metamap, building AABBs, district
/// polygons and static markers.
///
/// Junction connector lanes are dropped: they are 2–4 m stubs that would only
/// thicken the crossroads, and keeping the 421 carriageway lanes under the
/// renderer's `4096` vertex budget keeps the follow view crisp.
/// Compatibility adapter used by the CPU minimap tests.
#[allow(dead_code)]
pub fn build_minimap_data(
    map: &CityMetaMap,
    building_aabbs: &[Aabb],
    districts: &[DistrictPolygon],
    markers: &[MapMarker],
) -> MinimapData {
    let mut roads = Vec::with_capacity(map.lanes.len());
    for lane in &map.lanes {
        if lane.lane_kind == LaneKindTag::Junction {
            continue;
        }
        let mut points = lane
            .control_points
            .iter()
            .map(|p| Vec2::new(p[0], p[2]))
            .collect::<Vec<_>>();
        if points.len() < 2
            && let Some((start, end)) = map.lane_ends(lane.id)
        {
            points = vec![Vec2::new(start.x, start.z), Vec2::new(end.x, end.z)];
        }
        points.retain(|p| p.is_finite());
        if points.len() < 2 {
            continue;
        }
        roads.push(MinimapRoad {
            points,
            class: road_class(lane.class),
            // Two lanes of a carriageway read as one band on the minimap.
            width_m: (lane.width_m * 2.0).max(road_class(lane.class).default_width_m() * 0.4),
        });
    }

    let buildings = building_aabbs
        .iter()
        .map(|bounds| MinimapBuilding {
            footprint: aabb_footprint(*bounds),
            height_m: (bounds.max.y - bounds.min.y).max(0.0),
        })
        .collect();

    let districts = districts
        .iter()
        .map(|district| MinimapDistrict {
            name: district.name.clone(),
            polygon: district.polygon.clone(),
            tint: district.tint,
        })
        .collect();

    let markers = markers
        .iter()
        .filter(|marker| marker.pos.is_finite())
        .map(|marker| MinimapMarker {
            pos: Vec2::new(marker.pos.x, marker.pos.z),
            kind: marker.kind,
        })
        .collect();

    MinimapData {
        revision: 1,
        roads,
        lanes: Vec::new(),
        buildings,
        districts,
        markers,
        ..MinimapData::default()
    }
}

/// Coarse full-map document for the `Fixed` view: major roads, district shading
/// and markers only. The 136 reference-pixel panel cannot resolve side streets
/// or building footprints, and dropping them keeps the full map inside the
/// renderer's 4096-vertex budget instead of truncating it.
pub fn build_minimap_overview(data: &MinimapData) -> MinimapData {
    // One merged zoning rectangle per district: the 60 per-chunk rectangles
    // would cost more vertices than the full map has left.
    let mut zones: Vec<MinimapDistrict> = Vec::new();
    for district in &data.districts {
        let Some(first) = district.polygon.first().copied() else {
            continue;
        };
        let (mut min, mut max) = (first, first);
        for point in &district.polygon {
            min = min.min(*point);
            max = max.max(*point);
        }
        if let Some(existing) = zones.iter_mut().find(|zone| zone.name == district.name) {
            for point in &existing.polygon {
                min = min.min(*point);
                max = max.max(*point);
            }
            existing.polygon = rect(min, max);
        } else {
            zones.push(MinimapDistrict {
                name: district.name.clone(),
                polygon: rect(min, max),
                tint: district.tint,
            });
        }
    }
    MinimapData {
        revision: data.revision + 1,
        roads: data
            .roads
            .iter()
            .filter(|road| {
                matches!(
                    road.class,
                    MinimapRoadClass::Highway | MinimapRoadClass::Arterial
                )
            })
            .cloned()
            .collect(),
        lanes: Vec::new(),
        buildings: Vec::new(),
        districts: zones,
        markers: data.markers.clone(),
        // Water and the wall are static silhouette layers: they cost the same
        // few hundred vertices at every zoom, so the overview keeps them.
        water: data.water.clone(),
        blocks: Vec::new(),
        wall: data.wall.clone(),
        // Gates are navigation targets, not detail: the overview keeps every
        // one and the renderer declutters them at draw time.
        gates: data.gates.clone(),
    }
}

/// XZ rectangle polygon.
fn rect(min: Vec2, max: Vec2) -> Vec<Vec2> {
    vec![min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)]
}

/// Bounds of the playable city envelope (`CITY_BOUNDS` XZ), for the fixed view.
pub fn city_bounds() -> MinimapBounds {
    let (lo, hi) = crate::city_chunks::active_bounds_xz();
    MinimapBounds::new(lo, hi)
}

/// Full-map projection for a HUD panel, honouring the panel aspect ratio.
pub fn fixed_projection(panel: engine_render::UiRect) -> MinimapProjection {
    MinimapProjection::fit(panel, city_bounds())
}

/// One compiled route polyline (`v025/route/<name>`).
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledRoute {
    pub id: String,
    pub kind: String,
    pub points: Vec<Vec2>,
}

/// The compiled gameplay routes the minimap draws.
///
/// W1 publishes them in the compiled fixture; the adapter reads that document
/// instead of re-deriving a route from two lane endpoints, so a bend survives.
pub fn compiled_routes() -> Vec<CompiledRoute> {
    let fixture = plan::compile().fixture_json();
    let Ok(document) = serde_json::from_str::<serde_json::Value>(fixture) else {
        return Vec::new();
    };
    let Some(rows) = document.get("routes").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let id = row.get("id")?.as_str()?.to_string();
            let kind = row
                .get("kind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("walk")
                .to_string();
            let points: Vec<Vec2> = row
                .get("points")?
                .as_array()?
                .iter()
                .filter_map(|point| {
                    let values = point.as_array()?;
                    Some(Vec2::new(
                        values.first()?.as_f64()? as f32,
                        values.get(1)?.as_f64()? as f32,
                    ))
                })
                .collect();
            (points.len() >= 2).then_some(CompiledRoute { id, kind, points })
        })
        .collect()
}

/// Compiled id of one 128 m city chunk (`hk026:chunk:<cx>,<cz>`).
pub fn compiled_chunk_id(coord: (i16, i16)) -> String {
    format!("hk026:chunk:{},{}", coord.0, coord.1)
}

/// Compiled surface under `pos`, sampled from W1's shared station table.
///
/// This is the only place the minimap names a surface: it samples the published
/// 4 m station grid, never an inline coordinate or a hand-typed surface table.
pub fn compiled_surface_at(pos: Vec2, tolerance_m: f32) -> Option<&'static str> {
    let tolerance_sq = tolerance_m.max(0.0) * tolerance_m.max(0.0);
    sampled_station_table()
        .rows
        .iter()
        .filter_map(|row| {
            let (x, z) = (row.pos[0], row.pos[2]);
            let distance_sq = (x - pos.x) * (x - pos.x) + (z - pos.y) * (z - pos.y);
            (distance_sq <= tolerance_sq).then_some((distance_sq, row.surface_id.as_str()))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, surface)| surface)
}

/// Static markers resolved strictly through W1's compiled ledger ids.
///
/// The ids are the catalogue's semantic ids; the positions come from the
/// compiled ledger row, so a moved district rebinds one row instead of the host
/// reading a raw coordinate array. A missing id is an error, never a fallback.
///
/// v0.2.9: a slice, not `[(&str, bool); 14]`. The shipped slice keeps its
/// fourteen rows; the walled-city expansion adds its seventeen gates from
/// `walled_city.json`, so neither list carries a compile-time length.
pub const COMPILED_MARKER_IDS: &[(&str, bool)] = &[
    ("exfil_midlevels_helipad", true),
    ("exfil_star_ferry_tunnel", true),
    ("exfil_mtr_emergency_exit", true),
    ("fixer_auntie_mei", false),
    ("fixer_kieran_vance", false),
    ("fixer_zero_nine", false),
    ("fixer_big_fai", false),
    // The ten high-value loot anchors ride the ledger for the same reason.
    ("loot_colonial_bank_vault", false),
    ("loot_tram_depot_cashbox", false),
    ("loot_wet_market_reserve", false),
    ("loot_midlevels_mezzanine", false),
    ("loot_midlevels_skybridge", false),
    ("loot_lkf_bar_backroom", false),
    ("loot_helipad_supply_crate", false),
];

/// Markers resolved through the compiled ledger, filtered by the owner selector.
pub fn compiled_markers(
    selector: &crate::w4_manifest::DistrictSelector,
) -> Result<Vec<MapMarker>, String> {
    let compiled = plan::compile();
    let mut markers = Vec::with_capacity(COMPILED_MARKER_IDS.len());
    for &(id, extraction) in COMPILED_MARKER_IDS {
        let row = compiled
            .ledger_row(id)
            .ok_or_else(|| format!("{id}: compiled ledger row missing"))?;
        let pos = row
            .pos
            .ok_or_else(|| format!("{id}: compiled ledger row has no position"))?;
        if let Some(district) = compiled_district_at(pos.x, pos.z) {
            if !selector.permits(district) {
                continue;
            }
        }
        markers.push(MapMarker {
            pos,
            kind: if extraction {
                MinimapMarkerKind::Extraction
            } else {
                MinimapMarkerKind::Poi
            },
        });
    }
    Ok(markers)
}

/// District owner of the compiled chunk containing `(x, z)`, by containment.
pub fn compiled_district_at(x: f32, z: f32) -> Option<&'static str> {
    plan::compile().districts.chunks.iter().find_map(|row| {
        let [min_x, min_z, max_x, max_z] = row.rect_xz.unwrap_or_else(|| {
            let (cx, cz) = row.coord;
            let origin_x = f32::from(cx) * 128.0;
            let origin_z = f32::from(cz) * 128.0;
            [origin_x, origin_z, origin_x + 128.0, origin_z + 128.0]
        });
        (x >= min_x && x < max_x && z >= min_z && z < max_z).then_some(row.district.as_str())
    })
}

/// Human-readable district containing the local player's current world point.
pub fn current_district_label(pos: Vec3) -> Option<&'static str> {
    let district = if crate::city_chunks::geography_cq::active() {
        crate::city_chunks::geography_cq::district_of(pos.x, pos.z)
    } else {
        let wire_id = compiled_district_at(pos.x, pos.z)?;
        DistrictId::from_wire(wire_id)?
    };
    Some(district_label(district))
}

/// The compiled ids one minimap document was built from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompiledMinimapIndex {
    /// 60 chunk ids (`hk026:chunk:<cx>,<cz>`) unless a district was rejected.
    pub chunk_ids: Vec<String>,
    /// Compiled metamap lane ids (`road:<id>`) that survived the selector.
    pub lane_ids: Vec<String>,
    /// Compiled route ids (`v025/route/<name>`) that survived the selector.
    pub route_ids: Vec<String>,
    /// Marker ids resolved through the ledger.
    pub marker_ids: Vec<String>,
    /// Districts the owner selector switched off.
    pub rejected_districts: Vec<String>,
}

/// Builds the minimap document from W1's compiled district rows.
///
/// District shading comes from `districts.chunks` (ids and `rect_xz`), roads
/// from the compiled metamap lanes attributed to their owner district, and
/// markers from [`compiled_markers`]. No consumer recomputes a district polygon
/// from a coordinate constant.
pub fn build_compiled_minimap(
    selector: &crate::w4_manifest::DistrictSelector,
    map: &CityMetaMap,
    building_aabbs: &[Aabb],
) -> Result<(MinimapData, CompiledMinimapIndex), String> {
    let compiled = plan::compile();
    let mut index = CompiledMinimapIndex {
        rejected_districts: selector.rejected().map(str::to_string).collect(),
        ..CompiledMinimapIndex::default()
    };
    let mut districts = Vec::new();
    for row in &compiled.districts.chunks {
        if !selector.permits(&row.district) {
            continue;
        }
        let [min_x, min_z, max_x, max_z] = row.rect_xz.unwrap_or_else(|| {
            let (cx, cz) = row.coord;
            let origin_x = f32::from(cx) * 128.0;
            let origin_z = f32::from(cz) * 128.0;
            [origin_x, origin_z, origin_x + 128.0, origin_z + 128.0]
        });
        index.chunk_ids.push(compiled_chunk_id(row.coord));
        districts.push(DistrictPolygon {
            name: DistrictId::from_wire(&row.district)
                .map(district_label)
                .unwrap_or("CITY")
                .to_string(),
            tint: DistrictId::from_wire(&row.district)
                .map(district_tint)
                .unwrap_or([0.12, 0.12, 0.12, 0.55]),
            polygon: vec![
                Vec2::new(min_x, min_z),
                Vec2::new(max_x, min_z),
                Vec2::new(max_x, max_z),
                Vec2::new(min_x, max_z),
            ],
        });
    }
    let mut roads = Vec::with_capacity(map.lanes.len());
    for lane in &map.lanes {
        if lane.lane_kind == LaneKindTag::Junction {
            continue;
        }
        if !selector.permits(lane.district.wire_id()) {
            continue;
        }
        let mut points = lane
            .control_points
            .iter()
            .map(|p| Vec2::new(p[0], p[2]))
            .collect::<Vec<_>>();
        if points.len() < 2
            && let Some((start, end)) = map.lane_ends(lane.id)
        {
            points = vec![Vec2::new(start.x, start.z), Vec2::new(end.x, end.z)];
        }
        points.retain(|p| p.is_finite());
        if points.len() < 2 {
            continue;
        }
        index.lane_ids.push(format!("road:{}", lane.id));
        roads.push(MinimapRoad {
            points,
            class: road_class(lane.class),
            width_m: (lane.width_m * 2.0).max(road_class(lane.class).default_width_m() * 0.4),
        });
    }
    // Compiled through-routes: their multi-point polylines keep the bend the
    // two-endpoint lane document cannot express.
    for route in compiled_routes() {
        let crosses_rejected = route.points.iter().any(|point| {
            compiled_district_at(point.x, point.y)
                .is_some_and(|district| !selector.permits(district))
        });
        if crosses_rejected {
            continue;
        }
        index.route_ids.push(route.id);
        roads.push(MinimapRoad {
            points: route.points,
            class: if route.kind == "taxi" {
                MinimapRoadClass::Arterial
            } else {
                MinimapRoadClass::UrbanMain
            },
            width_m: if route.kind == "taxi" { 9.0 } else { 4.0 },
        });
    }
    let buildings = building_aabbs
        .iter()
        .filter(|bounds| {
            compiled_district_at(
                (bounds.min.x + bounds.max.x) * 0.5,
                (bounds.min.z + bounds.max.z) * 0.5,
            )
            .is_none_or(|district| selector.permits(district))
        })
        .map(|bounds| MinimapBuilding {
            footprint: aabb_footprint(*bounds),
            height_m: (bounds.max.y - bounds.min.y).max(0.0),
        })
        .collect();
    let markers = compiled_markers(selector)?;
    index.marker_ids = COMPILED_MARKER_IDS
        .iter()
        .filter(|(id, _)| compiled.ledger_row(id).is_some())
        .map(|(id, _)| (*id).to_string())
        .collect();
    let data = MinimapData {
        revision: 2,
        roads,
        lanes: Vec::new(),
        buildings,
        districts: districts
            .iter()
            .map(|district| MinimapDistrict {
                name: district.name.clone(),
                polygon: district.polygon.clone(),
                tint: district.tint,
            })
            .collect(),
        markers: markers
            .iter()
            .filter(|marker| marker.pos.is_finite())
            .map(|marker| MinimapMarker {
                pos: Vec2::new(marker.pos.x, marker.pos.z),
                kind: marker.kind,
            })
            .collect(),
        ..MinimapData::default()
    };
    Ok((data, index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city_chunks::geography::city_metamap;
    use crate::w4_manifest::DistrictSelector;
    use engine_render::{UiLayout, UiRect};

    #[test]
    fn adapter_drops_junction_stubs_and_keeps_carriageways() {
        let map = city_metamap();
        let data = build_minimap_data(map, &[], &[], &[]);
        let carriageways = map
            .lanes
            .iter()
            .filter(|lane| lane.lane_kind != LaneKindTag::Junction)
            .count();
        assert_eq!(data.roads.len(), carriageways);
        assert!(data.roads.len() > 300);
        assert!(data.roads.iter().all(|road| road.points.len() >= 2));
    }

    #[test]
    fn adapter_maps_every_road_class() {
        assert_eq!(
            road_class(RoadClass::WaterfrontHighway),
            MinimapRoadClass::Highway
        );
        assert_eq!(
            road_class(RoadClass::TramArterial),
            MinimapRoadClass::Arterial
        );
        assert_eq!(
            road_class(RoadClass::UrbanMain),
            MinimapRoadClass::UrbanMain
        );
        assert_eq!(
            road_class(RoadClass::SideStreet),
            MinimapRoadClass::SideStreet
        );
        assert_eq!(road_class(RoadClass::SteepAlley), MinimapRoadClass::Alley);
        assert_eq!(
            road_class(RoadClass::ElevatedFlyover),
            MinimapRoadClass::Flyover
        );
    }

    #[test]
    fn buildings_and_districts_survive_the_translation() {
        let map = city_metamap();
        let aabbs = [
            Aabb::from_center_half(Vec3::new(10.0, 8.0, 20.0), Vec3::new(4.0, 8.0, 6.0)),
            Aabb::from_center_half(Vec3::new(-30.0, 12.0, -5.0), Vec3::new(3.0, 12.0, 3.0)),
        ];
        let districts = city_district_polygons(map);
        let data = build_minimap_data(map, &aabbs, &districts, &[]);
        assert_eq!(data.buildings.len(), 2);
        assert_eq!(data.districts.len(), map.chunks.len());
        assert_eq!(data.buildings[0].height_m, 16.0);
        let first = &data.buildings[0].footprint;
        assert_eq!(first.len(), 4);
        assert!((first[0] - Vec2::new(6.0, 14.0)).length() < 1e-4);
        assert!((first[2] - Vec2::new(14.0, 26.0)).length() < 1e-4);
    }

    #[test]
    fn markers_keep_their_kind_and_drop_non_finite_points() {
        let map = city_metamap();
        let markers = [
            MapMarker {
                pos: Vec3::new(12.0, 1.0, -8.0),
                kind: MinimapMarkerKind::Extraction,
            },
            MapMarker {
                pos: Vec3::new(f32::NAN, 0.0, 0.0),
                kind: MinimapMarkerKind::Poi,
            },
        ];
        let data = build_minimap_data(map, &[], &[], &markers);
        assert_eq!(data.markers.len(), 1);
        assert_eq!(data.markers[0].kind, MinimapMarkerKind::Extraction);
        assert_eq!(
            data.markers[0].kind.icon_kind(),
            engine_render::MinimapIconKind::Extraction
        );
        assert_eq!(data.markers[0].pos, Vec2::new(12.0, -8.0));
    }

    #[test]
    fn shipped_slice_keeps_its_fourteen_markers_and_no_expansion_layers() {
        let (data, index) = build_compiled_minimap(
            &DistrictSelector::all_enabled(),
            crate::city_chunks::geography_cq::metamap(),
            &[],
        )
        .expect("shipped slice compiles");
        assert_eq!(COMPILED_MARKER_IDS.len(), 14);
        assert_eq!(data.markers.len(), COMPILED_MARKER_IDS.len());
        assert_eq!(index.marker_ids.len(), COMPILED_MARKER_IDS.len());
        assert_eq!(
            index.marker_ids,
            COMPILED_MARKER_IDS
                .iter()
                .map(|(id, _)| (*id).to_string())
                .collect::<Vec<_>>()
        );
        // The expansion layers are data, not inferred: the slice has none.
        assert!(data.water.is_empty());
        assert!(data.blocks.is_empty());
        assert!(data.wall.is_empty());
        assert!(data.gates.is_empty());
    }

    /// FNV-1a over every f32 bit pattern of the HUD vertex stream.
    fn vertex_hash(vertices: &[engine_render::HudVertex]) -> u64 {
        fn feed(hash: &mut u64, bits: u32) {
            for byte in bits.to_le_bytes() {
                *hash ^= u64::from(byte);
                *hash = hash.wrapping_mul(0x100_0000_01b3);
            }
        }
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for vertex in vertices {
            feed(&mut hash, vertex.pos[0].to_bits());
            feed(&mut hash, vertex.pos[1].to_bits());
            feed(&mut hash, vertex.uv[0].to_bits());
            feed(&mut hash, vertex.uv[1].to_bits());
            for channel in vertex.color {
                feed(&mut hash, channel.to_bits());
            }
        }
        hash
    }

    #[test]
    fn shipped_slice_geometry_is_unchanged_from_v028() {
        use engine_render::{
            MINIMAP_VERTEX_BUDGET, MinimapLod, MinimapPose, MinimapRenderer, MinimapStyle,
            MinimapView,
        };
        // Golden hashes recorded on `origin/main` b1f9680 before the v0.2.9
        // generalization. The shipped slice must keep every layer, colour and
        // triangle; if this fails, a layer order, a width or the budget floor
        // changed under the current city.
        let map = crate::city_chunks::geography_cq::metamap();
        let (data, _) = build_compiled_minimap(
            &DistrictSelector::all_enabled(),
            map,
            &crate::city_chunks::geography_cq::lot_aabbs(),
        )
        .expect("shipped slice compiles");
        let overview = build_minimap_overview(&data);
        let (lo, hi) = crate::city_chunks::geography_cq::playable_bounds();
        let bounds = MinimapBounds::new(Vec2::new(lo.x, lo.z), Vec2::new(hi.x, hi.z));
        let spawn = crate::city_chunks::geography_cq::spawn_pose();
        let layout = UiLayout::new(1920, 1080, 1.0, None);
        let panel = UiRect {
            x: 0.0,
            y: 0.0,
            w: 136.0,
            h: 136.0,
        };
        let mut renderer = MinimapRenderer::new(MinimapStyle::default());
        let mut out = Vec::new();
        let stats = renderer.draw(
            &data,
            MinimapPose {
                position: Vec2::new(spawn.x, spawn.z),
                yaw: 0.6,
            },
            MinimapView::Follow,
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert_eq!(stats.lod, MinimapLod::Follow);
        assert_eq!(stats.budget, MINIMAP_VERTEX_BUDGET);
        assert_eq!(out.len(), 1905, "follow vertex count changed");
        assert_eq!(vertex_hash(&out), 0x2419_0b95_3da2_1eda);

        out.clear();
        let stats = renderer.draw(
            &overview,
            MinimapPose::default(),
            MinimapView::Fixed(bounds),
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert_eq!(stats.budget, MINIMAP_VERTEX_BUDGET);
        assert_eq!(out.len(), 354, "fixed vertex count changed");
        assert_eq!(vertex_hash(&out), 0x00d1_41b1_a832_42f1);
    }

    #[test]
    fn district_catalogue_is_a_lookup_not_a_closed_enum() {
        use crate::metamap::schema::{DISTRICT_CATALOGUE, DistrictId};
        for row in DISTRICT_CATALOGUE {
            assert_eq!(row.id.label(), row.label);
            assert_eq!(DistrictId::from_wire(row.id.wire_id()), Some(row.id));
        }
        // An unlisted district parses without a code change and renders with
        // the neutral fallback instead of failing the document.
        let custom = DistrictId::from_wire("qianximen_new").expect("open catalogue");
        assert_eq!(custom.wire_id(), "qianximen_new");
        assert_eq!(district_label(custom), "CITY");
        assert_eq!(district_tint(custom), [0.12, 0.12, 0.12, 0.55]);
        // Malformed ids are still rejected.
        assert!(DistrictId::from_wire("Central").is_none());
        assert!(DistrictId::from_wire("").is_none());
        assert!(DistrictId::from_wire("9lives").is_none());
    }

    #[test]
    fn fixed_projection_covers_the_city_and_clamps_markers() {
        let panel = UiRect {
            x: 0.0,
            y: 0.0,
            w: 136.0,
            h: 136.0,
        };
        let projection = fixed_projection(panel);
        let bounds = city_bounds();
        // The city envelope projects inside the panel rect.
        for corner in [
            bounds.min,
            Vec2::new(bounds.max.x, bounds.min.y),
            bounds.max,
            Vec2::new(bounds.min.x, bounds.max.y),
        ] {
            let screen = projection.project(corner);
            assert!(screen.x >= panel.x - 0.5 && screen.x <= panel.right() + 0.5);
            assert!(screen.y >= panel.y - 0.5 && screen.y <= panel.bottom() + 0.5);
        }
        // A point outside the map clamps to the panel edge with a `true` flag.
        let (clamped, was_clamped) =
            projection.clamp_to_panel(Vec2::new(bounds.max.x + 2_000.0, 0.0), 2.0);
        assert!(was_clamped);
        assert!(clamped.x <= panel.right() - 2.0 + 0.5);
    }

    #[test]
    fn projection_round_trips_world_points() {
        let panel = UiRect {
            x: 40.0,
            y: 12.0,
            w: 256.0,
            h: 180.0,
        };
        let projection = fixed_projection(panel);
        for point in [Vec2::new(0.0, 0.0), Vec2::new(320.0, -120.0)] {
            let screen = projection.project(point);
            let back = projection.unproject(screen);
            assert!((back - point).length() < 0.5, "{back:?} != {point:?}");
        }
    }

    #[test]
    fn overview_keeps_major_roads_and_drops_the_detail_layers() {
        let map = city_metamap();
        let data = build_minimap_data(map, &[], &city_district_polygons(map), &[]);
        let overview = build_minimap_overview(&data);
        assert!(!data.roads.is_empty());
        assert!(overview.roads.len() < data.roads.len());
        assert!(overview.buildings.is_empty());
        assert_eq!(
            overview.districts.len(),
            data.districts
                .iter()
                .map(|district| district.name.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        );
        assert!(
            overview.districts.len() <= 5,
            "districts were not merged: {}",
            overview.districts.len()
        );
        assert!(
            overview.roads.iter().all(|road| matches!(
                road.class,
                MinimapRoadClass::Highway | MinimapRoadClass::Arterial
            )),
            "overview kept a side street"
        );
    }

    #[test]
    fn data_bounds_cover_the_authored_city() {
        let map = city_metamap();
        let data = build_minimap_data(map, &[], &city_district_polygons(map), &[]);
        let bounds = data.bounds().expect("bounds");
        let city = city_bounds();
        assert!(bounds.contains(city.min));
        assert!(bounds.contains(city.max));
    }

    #[test]
    fn compiled_ids_drive_the_minimap_and_one_switch_keeps_the_other_four() {
        use crate::w4_manifest::DistrictSelector;

        let map = city_metamap();
        let (all_data, all_index) =
            build_compiled_minimap(&DistrictSelector::all_enabled(), map, &[]).expect("compiled");
        assert_eq!(all_index.chunk_ids.len(), 60, "60 compiled chunk ids");
        assert_eq!(all_index.chunk_ids[0], compiled_chunk_id((-3, -2)));
        assert!(all_index.lane_ids.len() > 300, "metamap lane ids survive");
        assert_eq!(
            all_index.marker_ids.len(),
            14,
            "every marker resolves by id"
        );
        assert_eq!(all_data.markers.len(), 14);
        assert_eq!(
            all_data.districts.len(),
            60,
            "one polygon per compiled chunk"
        );
        assert_eq!(
            build_minimap_overview(&all_data).districts.len(),
            5,
            "the overview merges the five compiled owners"
        );

        let rejected = DistrictSelector::reject("sheung_wan").expect("rehearsal reject");
        assert_eq!(rejected.rejected().collect::<Vec<_>>(), vec!["sheung_wan"]);
        let (_, rejected_index) = build_compiled_minimap(&rejected, map, &[]).expect("rejected");
        assert_eq!(
            rejected_index.chunk_ids.len(),
            52,
            "D1's eight chunks are off"
        );
        assert_eq!(rejected_index.rejected_districts, vec!["sheung_wan"]);
        for district in ["central", "admiralty", "wan_chai", "mid_levels"] {
            assert!(rejected.permits(district), "{district} keeps loading");
        }
        assert!(!rejected.permits("sheung_wan"));
        // The compiled world is untouched: one switch hides a district, it does
        // not roll the other four (or the integration) back.
        assert_eq!(plan::compile().districts.accepted.len(), 5);
        assert_eq!(plan::compile().districts.chunks.len(), 60);
    }

    #[test]
    fn minimap_projection_follows_the_compiled_bend_and_names_the_surface() {
        let routes = compiled_routes();
        let route = routes
            .iter()
            .find(|route| route.id == "v025/route/des_voeux_taxi")
            .expect("compiled taxi route");
        let first = *route.points.first().unwrap();
        let last = *route.points.last().unwrap();
        let chord = last - first;
        let chord_len = chord.length();
        let sagitta = route
            .points
            .iter()
            .map(|point| {
                let offset = *point - first;
                let t = (offset.dot(chord) / (chord_len * chord_len)).clamp(0.0, 1.0);
                (offset - chord * t).length()
            })
            .fold(0.0f32, f32::max);
        assert!(
            sagitta > 20.0,
            "the compiled route actually bends: {sagitta}"
        );

        let panel = engine_render::UiRect {
            x: 0.0,
            y: 0.0,
            w: 256.0,
            h: 256.0,
        };
        let projection = fixed_projection(panel);
        let projected: Vec<Vec2> = route
            .points
            .iter()
            .map(|p| projection.project(*p))
            .collect();
        assert!(
            projected
                .iter()
                .all(|p| p.x >= panel.x - 1.0 && p.x <= panel.right() + 1.0),
            "projected bend stays inside the panel"
        );
        assert!(
            projected
                .iter()
                .all(|p| p.y >= panel.y - 1.0 && p.y <= panel.bottom() + 1.0)
        );
        let screen_first = projected[0];
        let screen_last = *projected.last().unwrap();
        let screen_chord = screen_last - screen_first;
        let screen_sagitta = projected
            .iter()
            .map(|point| {
                let offset = *point - screen_first;
                let len_sq = screen_chord.length_squared().max(1e-6);
                let t = (offset.dot(screen_chord) / len_sq).clamp(0.0, 1.0);
                (offset - screen_chord * t).length()
            })
            .fold(0.0f32, f32::max);
        assert!(
            screen_sagitta > 2.0,
            "the projection keeps the bend instead of a chord: {screen_sagitta}"
        );

        let bend = route
            .points
            .iter()
            .max_by(|a, b| {
                let offset_a = **a - first;
                let offset_b = **b - first;
                let t_a = (offset_a.dot(chord) / (chord_len * chord_len)).clamp(0.0, 1.0);
                let t_b = (offset_b.dot(chord) / (chord_len * chord_len)).clamp(0.0, 1.0);
                (offset_a - chord * t_a)
                    .length()
                    .total_cmp(&(offset_b - chord * t_b).length())
            })
            .unwrap();
        let surface = compiled_surface_at(*bend, 12.0).expect("station table names the bend");
        assert!(
            surface.starts_with("hk026:surface:"),
            "surface is a compiled id: {surface}"
        );
        assert_eq!(
            compiled_surface_at(*bend, 12.0),
            Some(surface),
            "surface naming is deterministic"
        );
    }
}
