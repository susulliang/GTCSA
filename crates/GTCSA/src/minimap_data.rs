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
use engine_render::minimap::{
    MinimapLabel, MinimapLabelBucket, MinimapLabelPriority, MinimapPath, MinimapTextScript,
};
use engine_render::{
    MinimapBounds, MinimapBuilding, MinimapData, MinimapDistrict, MinimapMarker, MinimapMarkerKind,
    MinimapProjection, MinimapRoad, MinimapRoadClass,
};
use glam::{Vec2, Vec3};

/// Verified `name:zh` → `name:en` table for the named-street index.
///
/// Source: `map_sources/chongqing/old_city/streets.geojson` (ODbL-1.0,
/// © OpenStreetMap contributors). A name absent from this table has **no**
/// verified romanisation; the HUD falls back to the local name instead of
/// inventing a translation.
pub const VERIFIED_STREET_NAMES: &[(&str, &str)] = &[
    ("民族路", "Minzu Rd"),
    ("民权路", "Minquan Rd"),
    ("邹容路", "Zourong Rd"),
    ("中华路", "Zhonghua Rd"),
    ("新华路", "Xinhua Rd"),
    ("陕西路", "Shaanxi Rd"),
    ("打铜街", "Datong St"),
    ("棉花街", "Mianhua St"),
    ("临江路", "Linjiang Rd"),
    ("沧白路", "Cangbai Rd"),
    ("民生路", "Minsheng Rd"),
    ("八一路", "Bayi Rd"),
    ("解放东路", "Jiefang East Rd"),
    ("解放西路", "Jiefang West Rd"),
    ("凯旋路", "Kaixuan Rd"),
    ("中山一路", "Zhongshan 1st Rd"),
    ("金汤街", "Jintang St"),
    ("白象街", "Baixiang St"),
    ("和平路", "Heping Rd"),
    ("大同路", "Datong Rd"),
];

/// Verified Latin spelling for a Chinese street name, if the index has one.
pub fn verified_street_en(zh: &str) -> Option<String> {
    VERIFIED_STREET_NAMES
        .iter()
        .find(|(local, _)| *local == zh)
        .map(|(_, latin)| (*latin).to_string())
}

/// UI script for the active city. The Chinese slice reads its local names;
/// the Hong Kong map keeps its Latin names.
pub fn text_script() -> MinimapTextScript {
    if crate::city_chunks::geography_cq::active() {
        MinimapTextScript::Chinese
    } else {
        MinimapTextScript::Latin
    }
}

/// Attribution line the centered map must show (ODbL §4.3).
pub const MAP_ATTRIBUTION: &str = "© OpenStreetMap contributors · ODbL 1.0";
/// Elevation attribution for the CQ slice's terrain-derived heights.
pub const MAP_DEM_ATTRIBUTION: &str =
    "Elevation © DLR e.V. 2010-2014 & © Airbus DS 2014-2018 · Copernicus DEM";

/// Grid cell for the label buckets, matching the 128 m city chunk.
pub const LABEL_GRID_M: f32 = 128.0;

/// Road class → label hierarchy.
pub fn label_priority(class: RoadClass) -> MinimapLabelPriority {
    match class {
        RoadClass::WaterfrontHighway | RoadClass::TramArterial => MinimapLabelPriority::Arterial,
        RoadClass::UrbanMain => MinimapLabelPriority::Collector,
        RoadClass::SideStreet | RoadClass::SteepAlley | RoadClass::ElevatedFlyover => {
            MinimapLabelPriority::Local
        }
    }
}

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

/// Centered city-map document for the `Fixed` overlay.
///
/// Unlike the retired 136 px fixed radar, the centered panel is roughly 80% of
/// the safe area and can resolve the whole street hierarchy. It keeps every
/// road class, the building footprints, pedestrian paths, district shading,
/// rivers and the named runs, and it is built once at load time from the same
/// graph the follow radar uses (one graph, two presentations).
pub fn build_minimap_overview(data: &MinimapData) -> MinimapData {
    // One merged zoning rectangle per district: the 60 per-chunk rectangles
    // would read as a grid at full-city zoom.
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

    let mut walkways = data.walkways.clone();
    let mut labels = data.labels.clone();
    let mut water = data.water.clone();
    // The committed walled-frame extract is the only authored footway and river
    // layer for the CQ slice. Detect the slice from its own document rather than
    // the process-wide map selector so the CPU tests and captures get the same
    // layer as the runtime.
    let cq_slice = data.districts.iter().any(|district| {
        matches!(
            district.name.as_str(),
            "JIEFANGBEI" | "HONGYADONG" | "JIALING RIVERSIDE"
        )
    });
    if cq_slice {
        let frame = crate::city_chunks::walled_city::frame();
        for body in &frame.water {
            let polygon: Vec<Vec2> = body
                .ring
                .iter()
                .filter(|point| point[0].is_finite() && point[1].is_finite())
                .map(|point| Vec2::new(point[0], point[1]))
                .collect();
            if polygon.len() >= 3 {
                water.push(engine_render::MinimapWater { polygon });
            }
        }
        for street in &frame.streets {
            if street.class != "pedestrian" || street.points.len() < 2 {
                continue;
            }
            let points: Vec<Vec2> = street
                .points
                .iter()
                .filter(|point| point[0].is_finite() && point[1].is_finite())
                .map(|point| Vec2::new(point[0], point[1]))
                .collect();
            if points.len() < 2 {
                continue;
            }
            walkways.push(MinimapPath {
                points: points.clone(),
                width_m: street.width_m.max(1.0),
            });
            let name = street.name.trim();
            if !name.is_empty() {
                labels.push(MinimapLabel {
                    zh: name.to_string(),
                    en: verified_street_en(name),
                    points,
                    // The footway extract carries no deck height; an unknown
                    // height must not hide the path from the tracker.
                    y_m: f32::NAN,
                    level: 0,
                    width_m: street.width_m.max(1.0),
                    priority: MinimapLabelPriority::Path,
                    walk_only: true,
                });
            }
        }
    }
    let (label_buckets, label_cell_m) = build_label_grid(&labels);

    MinimapData {
        revision: data.revision + 1,
        // Every class: the centered map's width hierarchy is the point.
        roads: data.roads.clone(),
        lanes: Vec::new(),
        buildings: data.buildings.clone(),
        districts: zones,
        markers: data.markers.clone(),
        water,
        walkways,
        labels,
        label_buckets,
        label_cell_m,
        blocks: data.blocks.clone(),
        wall: data.wall.clone(),
        // Gates are navigation targets, not detail.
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
/// Retired 136 px fixed-view projection, kept for the geometry proof tests.
#[allow(dead_code)]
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

/// Point half way along a polyline by arc length.
///
/// A named run carries one label height for the whole run, so it is read at the
/// run's mid-station: that is the point a `NOW —` callout is most likely to be
/// near when the name shows.
fn polyline_midpoint(points: &[Vec2]) -> Vec2 {
    let Some(&first) = points.first() else {
        return Vec2::ZERO;
    };
    let Some(&last) = points.last() else {
        return first;
    };
    let total: f32 = points
        .windows(2)
        .map(|pair| pair[1].distance(pair[0]))
        .sum();
    if total <= f32::EPSILON {
        return (first + last) * 0.5;
    }
    let mut walked = 0.0;
    for pair in points.windows(2) {
        let span = pair[1].distance(pair[0]);
        if span > 0.0 && walked + span >= total * 0.5 {
            let t = (total * 0.5 - walked) / span;
            return pair[0].lerp(pair[1], t);
        }
        walked += span;
    }
    last
}

/// The plaza datum bend the document received, applied to a metamap height.
///
/// Only used for a named run the reconciled document cannot place; the same
/// weight, target and outside-the-square cut cap the regrade used, so such a
/// label still lands on the pavement rather than on the stale OSM node.
fn plaza_bent_label_y(reference: Vec2, y: f32) -> f32 {
    use crate::city_chunks::geography_cq;
    let distance = geography_cq::plaza_outside_m(reference.x, reference.y);
    let weight = geography_cq::plaza_datum_weight(distance);
    let requested = (geography_cq::plaza_walk_y() - y) * weight;
    let delta = if distance <= 0.0 {
        requested
    } else {
        requested.clamp(
            -crate::city_chunks::PLAZA_DATUM_CUT_M,
            crate::city_chunks::PLAZA_DATUM_CUT_M,
        )
    };
    y + delta
}

/// Height of one named minimap run.
///
/// With `reconciled_streets` the height is the reconciled street document's
/// grade at the run's mid-station, on the deck the lane names, so a label near
/// the square reads the bent pavement instead of the OSM node it replaced. The
/// metamap mean stays the fallback for a run the document cannot place.
fn lane_label_height(
    points: &[Vec2],
    metamap_y_m: f32,
    level: i16,
    reconciled_streets: bool,
) -> f32 {
    if !reconciled_streets {
        return metamap_y_m;
    }
    let reference = polyline_midpoint(points);
    let deck = level.clamp(-1, 1) as i8;
    match crate::city_chunks::geography_cq::street_grade_at(reference.x, reference.y, deck) {
        Some(grade) => grade.y_m,
        None => plaza_bent_label_y(reference, metamap_y_m),
    }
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
    let mut walkways: Vec<MinimapPath> = Vec::new();
    let mut labels = Vec::new();
    // The CQ lane graph still carries OSM node elevations, which the plaza
    // regrade moved by up to 19 m. Named runs on that graph read their height
    // from the reconciled street document instead, so the map and the world
    // agree. The HK metamap is its own authority and is left untouched.
    let reconciled_streets = std::ptr::eq(map, crate::city_chunks::geography_cq::metamap());
    if reconciled_streets && let Some(doc) = crate::city_chunks::cq_street_document() {
        // Use the live compiled & smoothed `streets_v012.json` road sections so
        // the M-key map roadways match the exact in-game street geometry.
        for section in &doc.sections {
            if section.layer < -1 || section.xyz_m.len() < 2 {
                continue;
            }
            let points: Vec<Vec2> = section
                .xyz_m
                .iter()
                .map(|p| Vec2::new(p[0], p[2]))
                .filter(|p| p.is_finite())
                .collect();
            if points.len() < 2 {
                continue;
            }
            let is_drive = section
                .access
                .contains(&crate::city_chunks::cq_street_contract::Access::Drive);
            let width_m = section
                .width_m
                .unwrap_or(if is_drive { 10.0 } else { 4.0 })
                .max(2.5);
            if is_drive {
                let class = if section.layer > 0 {
                    MinimapRoadClass::Flyover
                } else if width_m >= 20.0 {
                    MinimapRoadClass::Highway
                } else if width_m >= 14.0 {
                    MinimapRoadClass::Arterial
                } else if width_m >= 9.0 {
                    MinimapRoadClass::UrbanMain
                } else {
                    MinimapRoadClass::SideStreet
                };
                roads.push(MinimapRoad {
                    points: points.clone(),
                    class,
                    width_m,
                });
            } else {
                walkways.push(MinimapPath {
                    points: points.clone(),
                    width_m,
                });
            }
            if let Some(name_id) = section.name_id.as_deref()
                && let Some(entry) = doc.names.iter().find(|n| n.id == name_id)
            {
                let zh = entry.zh.trim();
                if !zh.is_empty() {
                    let y_m = section.xyz_m.iter().map(|p| p[1]).sum::<f32>()
                        / section.xyz_m.len().max(1) as f32;
                    labels.push(MinimapLabel {
                        zh: zh.to_string(),
                        en: entry.en.clone().or_else(|| verified_street_en(zh)),
                        points,
                        y_m,
                        level: section.layer as i16,
                        width_m,
                        priority: if is_drive && width_m >= 14.0 {
                            MinimapLabelPriority::Arterial
                        } else if is_drive {
                            MinimapLabelPriority::Collector
                        } else {
                            MinimapLabelPriority::Path
                        },
                        walk_only: !is_drive,
                    });
                }
            }
        }
    }
    for lane in &map.lanes {
        if lane.lane_kind == LaneKindTag::Junction {
            continue;
        }
        if !selector.permits(lane.district.wire_id()) {
            continue;
        }
        index.lane_ids.push(format!("road:{}", lane.id));
        if reconciled_streets && !roads.is_empty() {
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
            points: points.clone(),
            class: road_class(lane.class),
            width_m: (lane.width_m * 2.0).max(road_class(lane.class).default_width_m() * 0.4),
        });
        // One named run per lane. Repeated names across a street are separate
        // candidates; the HUD keeps only separated spans, and the tracker
        // matches whichever run is closest.
        let name = lane.street_name.trim();
        if !name.is_empty() {
            let level = if lane.bridge {
                1
            } else if lane.tunnel {
                -1
            } else {
                0
            };
            let metamap_y_m = lane
                .control_points
                .iter()
                .map(|point| point[1])
                .sum::<f32>()
                / lane.control_points.len().max(1) as f32;
            let y_m = lane_label_height(&points, metamap_y_m, level, reconciled_streets);
            labels.push(MinimapLabel {
                zh: name.to_string(),
                en: verified_street_en(name),
                points,
                y_m,
                level,
                width_m: lane.width_m.max(2.0),
                priority: label_priority(lane.class),
                walk_only: false,
            });
        }
    }
    let (label_buckets, label_cell_m) = build_label_grid(&labels);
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
    let buildings: Vec<MinimapBuilding> = if reconciled_streets {
        crate::city_chunks::geography_cq::lot_footprints()
            .into_iter()
            .map(|(footprint, height_m)| MinimapBuilding {
                footprint,
                height_m,
            })
            .collect()
    } else {
        building_aabbs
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
            .collect()
    };
    let markers = compiled_markers(selector)?;
    index.marker_ids = COMPILED_MARKER_IDS
        .iter()
        .filter(|(id, _)| compiled.ledger_row(id).is_some())
        .map(|(id, _)| (*id).to_string())
        .collect();
    let mut minimap_markers: Vec<MinimapMarker> = markers
        .iter()
        .filter(|marker| marker.pos.is_finite())
        .map(|marker| MinimapMarker {
            pos: Vec2::new(marker.pos.x, marker.pos.z),
            kind: marker.kind,
        })
        .collect();
    if reconciled_streets {
        for st in &crate::subway_line1::STATIONS {
            minimap_markers.push(MinimapMarker {
                pos: Vec2::from_array(st.entrance_xz),
                kind: MinimapMarkerKind::Poi,
            });
        }
    }
    let data = MinimapData {
        revision: 2,
        roads,
        lanes: Vec::new(),
        walkways,
        buildings,
        districts: districts
            .iter()
            .map(|district| MinimapDistrict {
                name: district.name.clone(),
                polygon: district.polygon.clone(),
                tint: district.tint,
            })
            .collect(),
        markers: minimap_markers,
        labels,
        label_buckets,
        label_cell_m,
        ..MinimapData::default()
    };
    Ok((data, index))
}

/// Builds the 128 m label grid once. A label is filed in every cell its
/// bounding box touches, so a road crossing a chunk seam is still found from
/// either side.
fn build_label_grid(labels: &[MinimapLabel]) -> (Vec<MinimapLabelBucket>, f32) {
    let cell = LABEL_GRID_M.max(1.0);
    let mut buckets: Vec<MinimapLabelBucket> = Vec::new();
    for (index, label) in labels.iter().enumerate() {
        let Some(bounds) = MinimapBounds::from_points(&label.points) else {
            continue;
        };
        let cx0 = (bounds.min.x / cell).floor() as i16;
        let cz0 = (bounds.min.y / cell).floor() as i16;
        let cx1 = (bounds.max.x / cell).floor() as i16;
        let cz1 = (bounds.max.y / cell).floor() as i16;
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                match buckets
                    .iter_mut()
                    .find(|bucket| bucket.cx == cx && bucket.cz == cz)
                {
                    Some(bucket) => bucket.labels.push(index as u32),
                    None => buckets.push(MinimapLabelBucket {
                        cx,
                        cz,
                        labels: vec![index as u32],
                    }),
                }
            }
        }
    }
    (buckets, cell)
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
        assert_eq!(out.len(), 1848, "follow vertex count changed");
        // Re-pinned for v0.2.13: the street/footprint reconciliation moves and
        // resizes 17 parcels before `lot_aabbs()` is read, so the building layer
        // of the follow radar changes with the corrected footprints (1905 → 1848
        // vertices). Nothing else about the layer moved.
        assert_eq!(vertex_hash(&out), 0x54e7_a682_c601_a0a9);

        // The small fixed view is retired by v0.2.12 (`M` opens the centered
        // overlay instead). Its document is now the full street hierarchy, so
        // the old 354-vertex hash no longer applies; the follow radar above is
        // the golden that must not move.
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
        assert!(!stats.budget_hit, "the overview must not clip");
        assert!(out.len() > 354, "the centered document kept its hierarchy");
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
    fn centered_overview_keeps_the_street_hierarchy_and_merges_districts() {
        let map = city_metamap();
        let data = build_minimap_data(map, &[], &city_district_polygons(map), &[]);
        let overview = build_minimap_overview(&data);
        assert!(!data.roads.is_empty());
        // The centered map is a real street map, not a district list: every
        // class survives, including side streets and alleys.
        assert_eq!(overview.roads.len(), data.roads.len());
        assert!(
            overview
                .roads
                .iter()
                .any(|road| road.class == MinimapRoadClass::SideStreet)
        );
        assert_eq!(overview.buildings.len(), data.buildings.len());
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

    /// Minimal adapter over the v0.2.12 contract fixture. Test-only: the fixture
    /// is synthetic and never shipped as map content.
    fn fixture_minimap() -> MinimapData {
        use crate::city_chunks::cq_street_contract::{Access, NamePriority, StreetDocument};

        let document = StreetDocument::fixture().expect("fixture validates");
        let mut roads = Vec::new();
        let mut walkways = Vec::new();
        for section in &document.sections {
            let points: Vec<Vec2> = section
                .xyz_m
                .iter()
                .map(|point| Vec2::new(point[0], point[2]))
                .collect();
            if points.len() < 2 {
                continue;
            }
            roads.push(MinimapRoad {
                points: points.clone(),
                class: if section.layer > 0 {
                    MinimapRoadClass::Flyover
                } else if section.access == vec![Access::Walk] {
                    MinimapRoadClass::SideStreet
                } else {
                    MinimapRoadClass::UrbanMain
                },
                width_m: section.width_m.unwrap_or(6.0),
            });
            if section.access == vec![Access::Walk] {
                walkways.push(MinimapPath {
                    points,
                    width_m: section.width_m.unwrap_or(4.0),
                });
            }
        }
        let mut labels = Vec::new();
        for run in &document.name_runs {
            let Some(name) = document.name(&run.name_id) else {
                continue;
            };
            let mut points = Vec::new();
            let mut y: f32 = 0.0;
            let mut samples: f32 = 0.0;
            let mut width = 6.0;
            let mut walk_only = true;
            for id in &run.section_ids {
                let Some(section) = document.section(id) else {
                    continue;
                };
                for point in &section.xyz_m {
                    points.push(Vec2::new(point[0], point[2]));
                    y += point[1];
                    samples += 1.0;
                }
                width = section.width_m.unwrap_or(width);
                walk_only &= section.access == vec![Access::Walk];
            }
            if points.len() < 2 {
                continue;
            }
            labels.push(MinimapLabel {
                zh: name.zh.clone(),
                en: name.en.clone().or_else(|| verified_street_en(&name.zh)),
                points,
                y_m: y / samples.max(1.0),
                level: run.levels.first().copied().unwrap_or(0) as i16,
                width_m: width,
                priority: match run.priority {
                    NamePriority::Arterial => MinimapLabelPriority::Arterial,
                    NamePriority::Collector => MinimapLabelPriority::Collector,
                    NamePriority::Local => MinimapLabelPriority::Local,
                },
                walk_only,
            });
        }
        let (label_buckets, label_cell_m) = build_label_grid(&labels);
        MinimapData {
            revision: 1,
            roads,
            walkways,
            labels,
            label_buckets,
            label_cell_m,
            ..MinimapData::default()
        }
    }

    fn label_named<'a>(data: &'a MinimapData, zh: &str) -> &'a MinimapLabel {
        data.labels
            .iter()
            .find(|label| label.zh == zh)
            .unwrap_or_else(|| panic!("fixture has {zh}"))
    }

    #[test]
    fn verified_names_cover_the_required_streets_and_never_invent() {
        for (zh, en) in [
            ("民族路", "Minzu Rd"),
            ("中华路", "Zhonghua Rd"),
            ("邹容路", "Zourong Rd"),
        ] {
            assert_eq!(verified_street_en(zh).as_deref(), Some(en));
        }
        // A local name with no verified romanisation falls back to itself.
        assert_eq!(verified_street_en("戴家巷"), None);
        let fixture = fixture_minimap();
        let ronan = label_named(&fixture, "罗南步行街");
        assert_eq!(
            ronan.text(engine_render::minimap::MinimapTextScript::Latin),
            "Ronan's Walk"
        );
        // A local name without a verified Latin spelling is shown as-is.
        let local = MinimapLabel {
            zh: "戴家巷".into(),
            en: verified_street_en("戴家巷"),
            points: vec![Vec2::ZERO, Vec2::X],
            y_m: 0.0,
            level: 0,
            width_m: 3.0,
            priority: MinimapLabelPriority::Local,
            walk_only: false,
        };
        assert_eq!(
            local.text(engine_render::minimap::MinimapTextScript::Latin),
            "戴家巷"
        );
        let unnamed = fixture.labels.iter().find(|label| label.zh.is_empty());
        assert!(unnamed.is_none(), "unnamed sections never become labels");
        for label in &fixture.labels {
            assert!(!label.zh.is_empty());
            if let Some(en) = &label.en {
                assert!(!en.is_empty());
            }
        }
    }

    #[test]
    fn label_grid_limits_the_search_to_current_and_neighbour_chunks() {
        let mut data = fixture_minimap();
        // A far-away label in another cell must not be returned near the origin.
        data.labels.push(MinimapLabel {
            zh: "远方路".into(),
            en: None,
            points: vec![Vec2::new(5_000.0, 5_000.0), Vec2::new(5_100.0, 5_000.0)],
            y_m: 0.0,
            level: 0,
            width_m: 8.0,
            priority: MinimapLabelPriority::Local,
            walk_only: false,
        });
        let far = data.labels.len() - 1;
        let (buckets, cell) = build_label_grid(&data.labels);
        data.label_buckets = buckets;
        data.label_cell_m = cell;
        let near = data.label_indices_near(Vec2::new(500.0, 660.0));
        assert!(!near.is_empty());
        assert!(!near.contains(&far), "a label five cells away was scanned");
        assert!(near.len() < data.labels.len());
        // Every returned label is actually in the 3x3 neighbourhood, and the
        // far label's bucket lies outside it.
        let cx = (500.0f32 / cell).floor() as i16;
        let cz = (660.0f32 / cell).floor() as i16;
        assert!(
            data.label_buckets
                .iter()
                .any(|bucket| { (bucket.cx - cx).abs() > 1 || (bucket.cz - cz).abs() > 1 })
        );
    }

    #[test]
    fn current_street_follows_a_gps_trace_through_a_named_intersection() {
        use engine_render::minimap::MinimapStreetTracker;

        let data = fixture_minimap();
        let mut tracker = MinimapStreetTracker::default();
        let mut now = 0.0f32;
        let mut tick = |tracker: &mut MinimapStreetTracker, pos: Vec2, yaw: f32| {
            now += 1.0 / 60.0;
            tracker.update(&data, pos, yaw, now)
        };
        // Approach on Zhonghua from the south, heading north.
        let north = -std::f32::consts::FRAC_PI_2;
        assert_eq!(
            tick(&mut tracker, Vec2::new(500.0, 620.0), north),
            Some(
                data.labels
                    .iter()
                    .position(|label| label.zh == "中华路")
                    .unwrap()
            )
        );
        // Enter the junction and turn east onto Minquan: the previous name is
        // retained until the challenger wins by the distance margin and the hold.
        let east = 0.0;
        let zhonghua = data
            .labels
            .iter()
            .position(|label| label.zh == "中华路")
            .unwrap();
        let minquan = data
            .labels
            .iter()
            .position(|label| label.zh == "民权路")
            .unwrap();
        assert_eq!(
            tick(&mut tracker, Vec2::new(500.0, 660.0), east),
            Some(zhonghua)
        );
        assert_eq!(
            tick(&mut tracker, Vec2::new(495.0, 660.0), east),
            Some(zhonghua)
        );
        let mut switched_at = None;
        for step in 0..40 {
            let _ = tick(&mut tracker, Vec2::new(495.0 - step as f32, 660.0), east);
            if tracker.current() == Some(minquan) {
                switched_at = Some(now);
                break;
            }
        }
        let switched_at = switched_at.expect("Minquan eventually wins");
        assert!(
            switched_at >= 0.4,
            "switched before the hold window: {switched_at}"
        );
        assert_eq!(tracker.current(), Some(minquan));
    }

    #[test]
    fn stale_names_clear_in_an_unnamed_alley_and_plaza_keeps_its_name() {
        use engine_render::minimap::MinimapStreetTracker;

        let data = fixture_minimap();
        let mut tracker = MinimapStreetTracker::default();
        let mut now = 0.0f32;
        let mut tick = |tracker: &mut MinimapStreetTracker, pos: Vec2| {
            now += 1.0 / 60.0;
            tracker.update(&data, pos, 0.0, now)
        };
        let minzu = data
            .labels
            .iter()
            .position(|label| label.zh == "民族路")
            .unwrap();
        assert_eq!(tick(&mut tracker, Vec2::new(340.0, 316.0)), Some(minzu));
        // Unnamed alley: no candidate, but the name survives the hold window.
        assert_eq!(tick(&mut tracker, Vec2::new(620.0, 720.0)), Some(minzu));
        for _ in 0..30 {
            let _ = tick(&mut tracker, Vec2::new(620.0, 720.0));
        }
        assert_eq!(
            tracker.current(),
            None,
            "an unnamed alley must not keep the previous street name"
        );
        // A named pedestrian way is a valid current street.
        let ronan = data
            .labels
            .iter()
            .position(|label| label.zh == "罗南步行街")
            .unwrap();
        assert_eq!(tick(&mut tracker, Vec2::new(340.0, 700.0)), Some(ronan));
    }

    #[test]
    fn gps_trace_across_intersection_alley_and_stacked_crossing_is_recorded() {
        use engine_render::minimap::MinimapStreetTracker;

        let data = fixture_minimap();
        let mut tracker = MinimapStreetTracker::default();
        let mut now = 0.0f32;
        let mut lines = vec![
            "# v0.2.12 map GPS trace (fixture, 60 Hz)".to_string(),
            "# t_s\tx\tz\tyaw\tcurrent_street".to_string(),
        ];
        let mut record = |tracker: &mut MinimapStreetTracker, pos: Vec2, yaw: f32, tag: &str| {
            now += 1.0 / 60.0;
            let current = tracker.update(&data, pos, yaw, now);
            let name = current
                .and_then(|index| data.labels.get(index))
                .map(|label| label.zh.clone())
                .unwrap_or_else(|| "-".to_string());
            lines.push(format!(
                "{now:.3}\t{:.1}\t{:.1}\t{yaw:.2}\t{name}\t{tag}",
                pos.x, pos.y
            ));
            current
        };
        // Named intersection: Zhonghua (north) meets Minquan (east).
        record(
            &mut tracker,
            Vec2::new(500.0, 620.0),
            -1.57,
            "zhonghua approach",
        );
        for step in 0..12 {
            record(
                &mut tracker,
                Vec2::new(500.0, 620.0 + step as f32 * 5.0),
                -1.57,
                "zhonghua",
            );
        }
        for step in 0..30 {
            record(
                &mut tracker,
                Vec2::new(495.0 - step as f32 * 1.5, 660.0),
                0.0,
                "minquan",
            );
        }
        // Unnamed alley: the old name survives the hold, then clears.
        for step in 0..30 {
            record(
                &mut tracker,
                Vec2::new(600.0 + step as f32, 700.0 + step as f32),
                0.0,
                "unnamed alley",
            );
        }
        // Stacked crossing: deck vs street at the same XZ.
        tracker.reset();
        tracker.player_height = Some(220.0);
        record(&mut tracker, Vec2::new(420.0, 359.0), 0.0, "deck");
        tracker.reset();
        tracker.player_height = Some(211.5);
        record(&mut tracker, Vec2::new(420.0, 359.0), 0.0, "under deck");
        let output =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../captures/v0212-map");
        std::fs::create_dir_all(&output).ok();
        std::fs::write(output.join("gps-trace.tsv"), lines.join("\n")).expect("write gps trace");
        assert!(lines.iter().any(|line| line.contains("中华路")));
        assert!(lines.iter().any(|line| line.contains("民权路")));
        assert!(lines.iter().any(|line| line.ends_with("unnamed alley")));
        assert!(lines.iter().any(|line| line.contains("沧白路")));
        assert!(lines.iter().any(|line| line.contains("民族路")));
    }

    #[test]
    fn stacked_crossing_uses_height_and_heading_not_the_lower_deck() {
        use engine_render::minimap::MinimapStreetTracker;

        let data = fixture_minimap();
        let minzu = data
            .labels
            .iter()
            .position(|label| label.zh == "民族路")
            .unwrap();
        let cangbai = data
            .labels
            .iter()
            .position(|label| label.zh == "沧白路")
            .unwrap();
        // The fixture's deck crosses Minzu at XZ ~ (420, 360).
        let crossing = Vec2::new(420.0, 359.0);
        let mut tracker = MinimapStreetTracker::default();
        tracker.player_height = Some(220.0);
        assert_eq!(
            tracker.update(&data, crossing, 0.0, 0.0),
            Some(cangbai),
            "on the deck the overpass wins"
        );
        let mut lower = MinimapStreetTracker::default();
        lower.player_height = Some(211.5);
        assert_eq!(
            lower.update(&data, crossing, 0.0, 0.0),
            Some(minzu),
            "under the deck the street wins"
        );
    }

    /// Nearest reconciled section grade to one map point, brute force.
    ///
    /// Test-only and deliberately independent of the adapter's sampled index:
    /// it projects onto every authored span of every section and reads the
    /// height from [`Section::sample`], which is the same query the road mesh
    /// uses.  A lane whose own deck is absent from the document may read a
    /// surface street directly above/below it, with the same tighter reach the
    /// adapter uses.
    fn nearest_section_grade(
        document: &crate::city_chunks::cq_street_contract::StreetDocument,
        point: Vec2,
        level: i16,
    ) -> Option<(f32, f32, &str, f32)> {
        use crate::city_chunks::cq_street_contract::Access;
        use crate::city_chunks::geography_cq::{STREET_DECK_FALLBACK_M, STREET_STATION_REACH_M};
        let mut best: Option<(u8, f32, f32, &str, f32)> = None;
        for section in &document.sections {
            if section.xyz_m.len() < 2 {
                continue;
            }
            if !section
                .access
                .iter()
                .any(|access| matches!(access, Access::Walk | Access::Drive))
            {
                continue;
            }
            // A stacked label reads its own deck first; another deck only when
            // no section of its own is in reach (see the adapter).
            let matches_deck = match level.signum() {
                1 => section.layer > 0,
                -1 => section.layer < 0,
                _ => section.layer == 0,
            };
            let stations = section.stations();
            for (index, pair) in section.xyz_m.windows(2).enumerate() {
                let (seg_x, seg_z) = (pair[1][0] - pair[0][0], pair[1][2] - pair[0][2]);
                let length_sq = seg_x * seg_x + seg_z * seg_z;
                if length_sq < 1e-6 {
                    continue;
                }
                let offset = (point.x - pair[0][0], point.y - pair[0][2]);
                let t = ((offset.0 * seg_x + offset.1 * seg_z) / length_sq).clamp(0.0, 1.0);
                let (px, pz) = (pair[0][0] + seg_x * t, pair[0][2] + seg_z * t);
                let distance = ((point.x - px).powi(2) + (point.y - pz).powi(2)).sqrt();
                if distance > STREET_STATION_REACH_M {
                    continue;
                }
                if !matches_deck && distance > STREET_DECK_FALLBACK_M {
                    continue;
                }
                let rank = if matches_deck { 0u8 } else { 1 };
                if best.as_ref().is_some_and(|(best_rank, best_distance, ..)| {
                    rank > *best_rank || (rank == *best_rank && distance >= *best_distance)
                }) {
                    continue;
                }
                let station = stations[index] + (stations[index + 1] - stations[index]) * t;
                let Ok(sample) = section.sample(station) else {
                    continue;
                };
                best = Some((rank, distance, sample.xyz[1], section.id.as_str(), station));
            }
        }
        best.map(|(_, distance, y, id, station)| (y, distance, id, station))
    }

    #[test]
    fn cq_minimap_labels_read_the_reconciled_street_grade() {
        let map = crate::city_chunks::geography_cq::metamap();
        let (data, _) = build_compiled_minimap(&DistrictSelector::all_enabled(), map, &[])
            .expect("compiled minimap");
        let document = crate::city_chunks::cq_street_document().expect("packaged streets");
        assert!(
            data.labels.len() > 100,
            "the CQ slice names {} street runs",
            data.labels.len()
        );

        let mut checked = 0;
        let mut unmatched: Vec<&MinimapLabel> = Vec::new();
        let mut worst = (0.0_f32, String::new());
        for label in &data.labels {
            let reference = polyline_midpoint(&label.points);
            let Some((section_y, distance, section, station)) =
                nearest_section_grade(document, reference, label.level)
            else {
                unmatched.push(label);
                continue;
            };
            let error = (label.y_m - section_y).abs();
            assert!(
                error <= 1.0,
                "{}: label y {:.2} m is {:.2} m off {section} at station {station:.1} m ({section_y:.2} m, {distance:.1} m away)",
                label.zh,
                label.y_m,
                error
            );
            if error > worst.0 {
                worst = (error, label.zh.clone());
            }
            checked += 1;
        }
        println!(
            "[minimap] label grade checked={checked} worst_error={:.2} m at {}",
            worst.0, worst.1
        );

        // The metamap names two alleys the compiled document never carries a
        // section for: they keep the plaza-bent OSM height (the document
        // fallback) and are named here instead of being counted as covered.
        // Every other run must read a section.
        let mut named_gap: Vec<&str> = unmatched.iter().map(|label| label.zh.as_str()).collect();
        named_gap.sort_unstable();
        named_gap.dedup();
        assert_eq!(
            named_gap,
            vec!["书院巷", "铁板巷"],
            "labels with no reconciled street section"
        );
        for label in &unmatched {
            assert!(
                !document.names.iter().any(|name| name.zh == label.zh
                    && name.kind == crate::city_chunks::cq_street_contract::NameKind::Street),
                "{} is named in the document, so it must read a section",
                label.zh
            );
            // Far from the square the bend has no weight, so the fallback is
            // the metamap height itself; assert it did not pick up a stray bend.
            let distance = crate::city_chunks::geography_cq::plaza_outside_m(
                polyline_midpoint(&label.points).x,
                polyline_midpoint(&label.points).y,
            );
            assert!(
                distance > crate::city_chunks::geography_cq::PLAZA_RECONCILE_R_M,
                "{} fallback sits {distance:.1} m from the square",
                label.zh
            );
        }

        // The square itself: every label whose mid-station is inside the plaza
        // footprint reads the plaza walking height, not the stale OSM node. A
        // run whose midpoint is past the rim may legitimately sit on a clamped
        // residual (the 12 m cut cap), and that is what the check above proves.
        let on_plaza: Vec<&MinimapLabel> = data
            .labels
            .iter()
            .filter(|label| {
                let reference = polyline_midpoint(&label.points);
                crate::city_chunks::geography_cq::plaza_outside_m(reference.x, reference.y) <= 0.0
            })
            .collect();
        assert!(
            !on_plaza.is_empty(),
            "no named run has its mid-station on the authored square"
        );
        let walk_y = crate::city_chunks::geography_cq::plaza_walk_y();
        for label in on_plaza {
            assert!(
                (label.y_m - walk_y).abs() <= 1.0,
                "{}: plaza label y {:.2} m vs walking height {walk_y:.2} m",
                label.zh,
                label.y_m
            );
        }
    }
}
