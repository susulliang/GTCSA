//! v0.2.9 walled-city expansion: one data document, no hard-coded lengths.
//!
//! The research pass (`map_sources/chongqing/old_city/`) reconstructs the
//! Ming-Qing walled city between 朝天门 and 通远门 in the shipped slice frame:
//! 2.39 km² inside a 6,545 m circuit, 17 gates, 225 street blocks, 183 128 m
//! chunks. [`document`] parses that published dataset once and exposes:
//!
//! * [`WalledCity::metamap`] — a schema-valid [`CityMetaMap`] built from the
//!   streets (sparse node/lane ids, negative chunk coordinates), so the
//!   expansion compiles and validates without a dense `0..N` contract;
//! * [`WalledCity::minimap`] — the neutral [`MinimapData`] with every layer the
//!   expansion needs (water, district tint, blocks, streets, wall, gates);
//! * [`WalledCity::overview`] — the full-city document used by the fixed view;
//! * [`WalledCityIndex`] — the ids one document was built from, so a dropped
//!   chunk, lane, block or gate is a test failure rather than a silent hole.
//!
//! The shipped 42-chunk slice keeps its own builder in
//! [`crate::minimap_data`]; nothing here changes its output.

use std::collections::HashMap;
use std::sync::OnceLock;

use glam::Vec2;
use serde::Deserialize;

use engine_render::{
    MinimapBlock, MinimapData, MinimapDistrict, MinimapGate, MinimapRoad, MinimapRoadClass,
    MinimapWall, MinimapWater,
};

use crate::metamap::schema::{
    CHUNK_SIZE_M, CITY_SCHEMA_VERSION, ChunkCoord, CityMetaMap, DistrictId, LaneKindTag, MetaChunk,
    MetaLaneSegment, MetaRoadNode, RoadClass,
};

/// Runtime copy of the generated document (`tools/build_cq_old_city.py`).
const WALLED_CITY_JSON: &str =
    include_str!("../../../assets/maps/chongqing_old_city/walled_city.json");

/// Document schema this build understands.
pub const WALLED_CITY_SCHEMA_VERSION: u32 = 1;
/// First node id of a built metamap. Deliberately far from zero so the sparse
/// id path (not the array slot) is the one the expansion exercises.
pub const NODE_ID_BASE: u32 = 100_000;
/// First lane id of a built metamap.
pub const LANE_ID_BASE: u32 = 500_000;
/// Coordinate quantum (centimetres) used to weld shared street vertices.
const WELD_SCALE: f32 = 100.0;

/// Slice-frame georeference the document publishes and the generator applied.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub struct Frame {
    pub lon0: f64,
    pub lat0: f64,
    pub x_scale_m_per_deg: f64,
    pub z_scale_m_per_deg: f64,
    pub x_offset_m: f64,
    pub z_offset_m: f64,
}

/// One district row authored by the document.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct DistrictRow {
    pub id: String,
    pub label: String,
    pub label_zh: String,
    pub tint: [f32; 4],
}

/// One 128 m streaming chunk of the walled city.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ChunkRow {
    pub cx: i16,
    pub cz: i16,
    pub district: String,
}

/// One street block (a face of the street arrangement inside the wall).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct BlockRow {
    pub id: String,
    pub area_m2: f32,
    pub polygon: Vec<[f32; 2]>,
}

/// One river polygon, closed against the view frame.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct WaterRow {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub polygon: Vec<[f32; 2]>,
}

/// The reconstructed city wall.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct WallRow {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub width_m: f32,
    pub length_m: f32,
    pub points: Vec<[f32; 2]>,
}

/// One gate control point with its documented state.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct GateRow {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub name_pinyin: String,
    pub open: bool,
    pub evidence: String,
    pub district: String,
    pub pos: [f32; 2],
}

/// One OSM highway way clipped to the walled city.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct StreetRow {
    pub id: String,
    pub osm_id: u64,
    pub name: String,
    pub name_en: String,
    pub highway: String,
    pub class: String,
    pub width_m: f32,
    pub speed_limit_mps: f32,
    pub bridge: bool,
    pub tunnel: bool,
    pub points: Vec<[f32; 2]>,
}

/// The whole generated document.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct WalledCity {
    pub doc: String,
    pub schema_version: u32,
    pub dataset: String,
    pub crs: String,
    pub licence: String,
    pub attribution: String,
    pub frame: Frame,
    pub source_sha256: HashMap<String, String>,
    pub districts: Vec<DistrictRow>,
    pub chunks: Vec<ChunkRow>,
    pub blocks: Vec<BlockRow>,
    pub water: Vec<WaterRow>,
    pub wall: WallRow,
    pub gates: Vec<GateRow>,
    pub streets: Vec<StreetRow>,
}

/// Ids one minimap document was built from. A dropped row changes one of these
/// vectors, which is what the coverage tests assert.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WalledCityIndex {
    /// One id per chunk (`cqoc:chunk:<cx>,<cz>`).
    pub chunk_ids: Vec<String>,
    /// One id per street (`cqoc:street:<osm id>`), the minimap's road lanes.
    pub lane_ids: Vec<String>,
    /// One id per block (`cqoc:block:<n>`).
    pub block_ids: Vec<String>,
    /// One id per gate (`cqoc:gate:<name>`).
    pub gate_ids: Vec<String>,
    /// One id per district, first-seen order.
    pub district_ids: Vec<String>,
}

/// Parses and validates the committed walled-city document once.
pub fn document() -> &'static WalledCity {
    static DOCUMENT: OnceLock<WalledCity> = OnceLock::new();
    DOCUMENT.get_or_init(|| {
        let document: WalledCity = serde_json::from_str(WALLED_CITY_JSON)
            .expect("assets/maps/chongqing_old_city/walled_city.json must stay JSON");
        document
            .validate()
            .expect("assets/maps/chongqing_old_city/walled_city.json must stay valid");
        document
    })
}

fn road_class_from_wire(value: &str) -> Option<MinimapRoadClass> {
    match value {
        "highway" => Some(MinimapRoadClass::Highway),
        "arterial" => Some(MinimapRoadClass::Arterial),
        "urban_main" => Some(MinimapRoadClass::UrbanMain),
        "side_street" => Some(MinimapRoadClass::SideStreet),
        "alley" => Some(MinimapRoadClass::Alley),
        "flyover" => Some(MinimapRoadClass::Flyover),
        _ => None,
    }
}

fn meta_road_class_from_wire(value: &str) -> Option<RoadClass> {
    match value {
        "highway" => Some(RoadClass::WaterfrontHighway),
        "arterial" => Some(RoadClass::TramArterial),
        "urban_main" => Some(RoadClass::UrbanMain),
        "side_street" => Some(RoadClass::SideStreet),
        "alley" => Some(RoadClass::SteepAlley),
        "flyover" => Some(RoadClass::ElevatedFlyover),
        _ => None,
    }
}

fn chunk_id(coord: (i16, i16)) -> String {
    format!("cqoc:chunk:{},{}", coord.0, coord.1)
}

impl WalledCity {
    /// Structural validation. Every length here is derived from the document;
    /// nothing asserts a compile-time count.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != WALLED_CITY_SCHEMA_VERSION {
            return Err(format!(
                "schema_version {} is not supported (expected {WALLED_CITY_SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        // The georeference is the published slice frame; a document that drifts
        // from it would silently stop matching the shipped city.
        let frame = Frame {
            lon0: 106.575,
            lat0: 29.571,
            x_scale_m_per_deg: 96898.57,
            z_scale_m_per_deg: 110845.24,
            x_offset_m: 512.0,
            z_offset_m: -512.0,
        };
        if self.frame != frame {
            return Err(format!(
                "frame {:?} is not the shipped Chongqing slice projection",
                self.frame
            ));
        }
        if self.districts.is_empty() {
            return Err("document has no districts".into());
        }
        let mut district_ids = std::collections::HashSet::new();
        for district in &self.districts {
            if DistrictId::from_wire(&district.id).is_none() {
                return Err(format!("'{}' is not a district wire id", district.id));
            }
            if !district_ids.insert(district.id.as_str()) {
                return Err(format!("duplicate district id {}", district.id));
            }
            if district.label.is_empty() || district.label_zh.is_empty() {
                return Err(format!("district {} has no label", district.id));
            }
            if !district
                .tint
                .iter()
                .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
            {
                return Err(format!("district {} has an invalid tint", district.id));
            }
        }
        if self.chunks.is_empty() {
            return Err("document has no chunks".into());
        }
        let mut chunk_coords = std::collections::HashSet::new();
        for chunk in &self.chunks {
            if !chunk_coords.insert((chunk.cx, chunk.cz)) {
                return Err(format!("duplicate chunk ({}, {})", chunk.cx, chunk.cz));
            }
            if !district_ids.contains(chunk.district.as_str()) {
                return Err(format!(
                    "chunk ({}, {}) names unknown district {}",
                    chunk.cx, chunk.cz, chunk.district
                ));
            }
        }
        if self.blocks.is_empty() {
            return Err("document has no blocks".into());
        }
        let mut block_ids = std::collections::HashSet::new();
        for block in &self.blocks {
            if !block_ids.insert(block.id.as_str()) {
                return Err(format!("duplicate block id {}", block.id));
            }
            if block.polygon.len() < 3 {
                return Err(format!("block {} has fewer than 3 points", block.id));
            }
            if !(block.area_m2 > 0.0) {
                return Err(format!("block {} has no area", block.id));
            }
            if !block
                .polygon
                .iter()
                .all(|point| point.iter().all(|value| value.is_finite()))
            {
                return Err(format!("block {} has a non-finite point", block.id));
            }
        }
        if self.water.is_empty() {
            return Err("document has no water".into());
        }
        for water in &self.water {
            if water.polygon.len() < 3 {
                return Err(format!("water {} has fewer than 3 points", water.id));
            }
        }
        if self.wall.points.len() < 4 {
            return Err("wall circuit has fewer than 4 points".into());
        }
        if self.wall.points.first() != self.wall.points.last() {
            return Err("wall circuit is not closed".into());
        }
        if !(self.wall.width_m > 0.0) || !(self.wall.length_m > 0.0) {
            return Err("wall has no width or length".into());
        }
        if self.gates.is_empty() {
            return Err("document has no gates".into());
        }
        let mut gate_ids = std::collections::HashSet::new();
        let mut gate_names = std::collections::HashSet::new();
        let mut open = 0usize;
        let mut closed = 0usize;
        for gate in &self.gates {
            if !gate_ids.insert(gate.id.as_str()) {
                return Err(format!("duplicate gate id {}", gate.id));
            }
            if !gate_names.insert(gate.name_zh.as_str()) {
                return Err(format!("duplicate gate name {}", gate.name_zh));
            }
            if gate.name_zh.is_empty() || gate.name_en.is_empty() || gate.id.is_empty() {
                return Err("a gate has no id or name".into());
            }
            if self.district_row(&gate.district).is_none() {
                return Err(format!("gate {} names unknown district", gate.id));
            }
            if gate.open {
                open += 1;
            } else {
                closed += 1;
            }
        }
        // A walled city needs a way in and a way to be sealed: both states are
        // part of the map's navigation contract.
        if open == 0 || closed == 0 {
            return Err(format!(
                "walled city needs open and closed gates (open {open}, closed {closed})"
            ));
        }
        if self.streets.is_empty() {
            return Err("document has no streets".into());
        }
        let mut street_ids = std::collections::HashSet::new();
        for street in &self.streets {
            if !street_ids.insert(street.id.as_str()) {
                return Err(format!("duplicate street id {}", street.id));
            }
            if street.points.len() < 2 {
                return Err(format!("street {} has fewer than 2 points", street.id));
            }
            if street.points.first() == street.points.last() && street.points.len() < 4 {
                return Err(format!("street {} is a degenerate loop", street.id));
            }
            if road_class_from_wire(&street.class).is_none() {
                return Err(format!(
                    "street {} has unknown class {}",
                    street.id, street.class
                ));
            }
            if !(street.width_m > 0.0) {
                return Err(format!("street {} has no width", street.id));
            }
            if !(0.5..=70.0).contains(&street.speed_limit_mps) {
                return Err(format!("street {} has an implausible speed", street.id));
            }
            if !street
                .points
                .iter()
                .all(|point| point.iter().all(|value| value.is_finite()))
            {
                return Err(format!("street {} has a non-finite point", street.id));
            }
        }
        Ok(())
    }

    /// District row by wire id.
    pub fn district_row(&self, id: &str) -> Option<&DistrictRow> {
        self.districts.iter().find(|row| row.id == id)
    }

    /// Chunk row containing `(x, z)`, floor-divided so negative coordinates
    /// stay in the cell they overlap.
    pub fn chunk_at(&self, x: f32, z: f32) -> Option<&ChunkRow> {
        let cx = (x / CHUNK_SIZE_M).floor() as i16;
        let cz = (z / CHUNK_SIZE_M).floor() as i16;
        self.chunks.iter().find(|row| row.cx == cx && row.cz == cz)
    }

    /// District of a point: its chunk's district, else the nearest gate's.
    pub fn district_at(&self, x: f32, z: f32) -> DistrictId {
        if let Some(chunk) = self.chunk_at(x, z) {
            return DistrictId::from_wire(&chunk.district).unwrap_or(DistrictId::Central);
        }
        let nearest = self.gates.iter().min_by(|a, b| {
            let da = (a.pos[0] - x).powi(2) + (a.pos[1] - z).powi(2);
            let db = (b.pos[0] - x).powi(2) + (b.pos[1] - z).powi(2);
            da.total_cmp(&db)
        });
        nearest
            .and_then(|gate| DistrictId::from_wire(&gate.district))
            .unwrap_or(DistrictId::Central)
    }

    /// XZ envelope of the 128 m chunk grid (the fixed-view bounds).
    pub fn chunk_bounds(&self) -> engine_render::MinimapBounds {
        let mut first = true;
        let mut min = Vec2::ZERO;
        let mut max = Vec2::ZERO;
        for chunk in &self.chunks {
            let origin = Vec2::new(
                f32::from(chunk.cx) * CHUNK_SIZE_M,
                f32::from(chunk.cz) * CHUNK_SIZE_M,
            );
            let corner = origin + Vec2::splat(CHUNK_SIZE_M);
            if first {
                min = origin;
                max = corner;
                first = false;
            } else {
                min = min.min(origin);
                max = max.max(corner);
            }
        }
        engine_render::MinimapBounds::new(min, max)
    }

    /// Builds a schema-valid metamap from the document's streets.
    ///
    /// Node and lane ids are sparse namespaces ([`NODE_ID_BASE`],
    /// [`LANE_ID_BASE`]) and chunk coordinates go negative west of the slice
    /// origin, which is exactly what the v0.2.8 dense `0..N` validation rejected.
    pub fn metamap(&self) -> CityMetaMap {
        let mut nodes: Vec<MetaRoadNode> = Vec::new();
        let mut lanes: Vec<MetaLaneSegment> = Vec::new();
        let mut welded: HashMap<(i64, i64), u32> = HashMap::new();
        for (index, street) in self.streets.iter().enumerate() {
            let mut node_ids = Vec::with_capacity(street.points.len());
            for point in &street.points {
                let key = (
                    (point[0] * WELD_SCALE).round() as i64,
                    (point[1] * WELD_SCALE).round() as i64,
                );
                let id = *welded.entry(key).or_insert_with(|| {
                    let id = NODE_ID_BASE + nodes.len() as u32;
                    nodes.push(MetaRoadNode {
                        id,
                        name: format!("cqoc:node:{id}"),
                        pos: [point[0], 0.0, point[1]],
                        junction_id: None,
                        width_m: 4.0,
                        lane_kind: LaneKindTag::Road,
                        stop: None,
                    });
                    id
                });
                node_ids.push(id);
            }
            let from_node = node_ids[0];
            // A closed ring shares its first and last node; binding `to_node`
            // to the second vertex keeps the lane valid while the centreline
            // still carries every point of the ring.
            let to_node = if node_ids.last() == Some(&from_node) {
                node_ids[1]
            } else {
                *node_ids.last().expect("street has two points")
            };
            let middle = street.points[street.points.len() / 2];
            lanes.push(MetaLaneSegment {
                id: LANE_ID_BASE + index as u32,
                street_name: if street.name.is_empty() {
                    format!("cqoc:street:{}", street.osm_id)
                } else {
                    street.name.clone()
                },
                district: self.district_at(middle[0], middle[1]),
                class: meta_road_class_from_wire(&street.class)
                    .expect("validated street class must map"),
                from_node,
                to_node,
                left_adjacent_lane: None,
                right_adjacent_lane: None,
                width_m: street.width_m,
                speed_limit_mps: street.speed_limit_mps,
                is_tram_track: false,
                control_points: street
                    .points
                    .iter()
                    .map(|point| [point[0], 0.0, point[1]])
                    .collect(),
                lane_kind: LaneKindTag::Road,
                two_way: false,
                stop_label: None,
                lanes_total: 1,
                bridge: street.bridge,
                tunnel: street.tunnel,
            });
        }
        // Per-chunk lane population (midpoint containment, floor-divided).
        let mut lane_counts: HashMap<(i16, i16), u32> = HashMap::new();
        for lane in &lanes {
            let middle = lane.control_points[lane.control_points.len() / 2];
            let cx = (middle[0] / CHUNK_SIZE_M).floor() as i16;
            let cz = (middle[2] / CHUNK_SIZE_M).floor() as i16;
            *lane_counts.entry((cx, cz)).or_default() += 1;
        }
        let chunks = self
            .chunks
            .iter()
            .map(|chunk| MetaChunk {
                coord: ChunkCoord::new(chunk.cx, chunk.cz),
                district: DistrictId::from_wire(&chunk.district)
                    .expect("validated chunk district must parse"),
                lane_count: lane_counts.get(&(chunk.cx, chunk.cz)).copied().unwrap_or(0),
                building_lots: 0,
            })
            .collect();
        CityMetaMap {
            schema_version: CITY_SCHEMA_VERSION,
            chunk_size_m: CHUNK_SIZE_M,
            chunks,
            nodes,
            lanes,
            intersections: Vec::new(),
            parked_vehicles: Vec::new(),
        }
    }

    /// Minimap document with every expansion layer.
    pub fn minimap(&self) -> (MinimapData, WalledCityIndex) {
        let mut index = WalledCityIndex::default();
        let mut district_seen = std::collections::BTreeSet::new();
        let mut districts = Vec::with_capacity(self.chunks.len());
        for chunk in &self.chunks {
            index.chunk_ids.push(chunk_id((chunk.cx, chunk.cz)));
            let district = DistrictId::from_wire(&chunk.district)
                .expect("validated chunk district must parse");
            district_seen.insert(district.wire_id());
            let origin = Vec2::new(
                f32::from(chunk.cx) * CHUNK_SIZE_M,
                f32::from(chunk.cz) * CHUNK_SIZE_M,
            );
            districts.push(MinimapDistrict {
                name: crate::minimap_data::district_label(district).to_string(),
                polygon: vec![
                    origin,
                    Vec2::new(origin.x + CHUNK_SIZE_M, origin.y),
                    origin + Vec2::splat(CHUNK_SIZE_M),
                    Vec2::new(origin.x, origin.y + CHUNK_SIZE_M),
                ],
                tint: crate::minimap_data::district_tint(district),
            });
        }
        index.district_ids = district_seen.into_iter().map(str::to_string).collect();

        let mut roads = Vec::with_capacity(self.streets.len());
        for street in &self.streets {
            index.lane_ids.push(street.id.clone());
            roads.push(MinimapRoad {
                points: street
                    .points
                    .iter()
                    .map(|point| Vec2::new(point[0], point[1]))
                    .collect(),
                class: road_class_from_wire(&street.class)
                    .expect("validated street class must map"),
                // A carriageway reads as one band; keep the authored width.
                width_m: street.width_m,
            });
        }

        let blocks = self
            .blocks
            .iter()
            .map(|block| {
                index.block_ids.push(block.id.clone());
                MinimapBlock {
                    polygon: block
                        .polygon
                        .iter()
                        .map(|point| Vec2::new(point[0], point[1]))
                        .collect(),
                }
            })
            .collect();

        let water = self
            .water
            .iter()
            .map(|row| MinimapWater {
                polygon: row
                    .polygon
                    .iter()
                    .map(|point| Vec2::new(point[0], point[1]))
                    .collect(),
            })
            .collect();

        let gates = self
            .gates
            .iter()
            .map(|gate| {
                index.gate_ids.push(gate.id.clone());
                MinimapGate {
                    name: gate.name_zh.clone(),
                    pos: Vec2::new(gate.pos[0], gate.pos[1]),
                    open: gate.open,
                }
            })
            .collect();

        let data = MinimapData {
            revision: 1,
            roads,
            lanes: Vec::new(),
            buildings: Vec::new(),
            districts,
            markers: Vec::new(),
            water,
            blocks,
            // v0.2.12 U: the walled-city document has no street-name runs or
            // pedestrian path layer of its own; the host adds them when it
            // builds the active-city document.
            walkways: Vec::new(),
            labels: Vec::new(),
            label_buckets: Vec::new(),
            label_cell_m: 0.0,
            wall: vec![MinimapWall {
                points: self
                    .wall
                    .points
                    .iter()
                    .map(|point| Vec2::new(point[0], point[1]))
                    .collect(),
                width_m: self.wall.width_m,
            }],
            gates,
        };
        (data, index)
    }

    /// Full-city document for the fixed view: arterial roads, water, wall,
    /// the per-chunk district mosaic and every gate.
    ///
    /// The shipped slice merges districts into one bounding box per district
    /// ([`crate::minimap_data::build_minimap_overview`]); that is right for a
    /// rectangular grid city, but the walled city is a snake around the
    /// confluence and nine bounding boxes would overlap most of the map. The
    /// walled document therefore keeps its 183 chunk quads: 366 triangles is
    /// affordable, and the mosaic follows the district boundary exactly.
    pub fn overview(&self) -> MinimapData {
        let (mut data, _) = self.minimap();
        data.revision += 1;
        data.blocks.clear();
        data.buildings.clear();
        data.lanes.clear();
        data.roads.retain(|road| {
            matches!(
                road.class,
                MinimapRoadClass::Highway | MinimapRoadClass::Arterial
            )
        });
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts() -> (usize, usize, usize, usize) {
        let document = document();
        (
            document.chunks.len(),
            document.blocks.len(),
            document.gates.len(),
            document.gates.iter().filter(|gate| gate.open).count(),
        )
    }

    #[test]
    fn committed_document_reproduces_the_research_census() {
        let document = document();
        let (chunks, blocks, gates, open) = counts();
        assert_eq!((chunks, blocks, gates, open), (183, 225, 17, 9));
        assert_eq!(gates - open, 8, "eight closed gates");
        assert_eq!(document.streets.len(), 446, "one lane per clipped OSM way");
        assert_eq!(document.water.len(), 2, "Yangtze and Jialing");
        assert!((document.wall.length_m - 6545.2).abs() < 1.0);
        assert_eq!(document.wall.points.len(), 297);
        assert!(
            document
                .chunks
                .iter()
                .any(|chunk| chunk.cx < 0 || chunk.cz < 0),
            "the city reaches west of the slice origin"
        );
    }

    #[test]
    fn district_rows_match_the_minimap_catalogue() {
        for row in &document().districts {
            let district = DistrictId::from_wire(&row.id).expect("catalogue wire id");
            assert_eq!(
                crate::minimap_data::district_tint(district),
                row.tint,
                "{} tint drifted",
                row.id
            );
            assert!(
                !crate::minimap_data::district_label(district).is_empty(),
                "{} has no label",
                row.id
            );
        }
    }

    #[test]
    fn gate_names_and_states_survive_the_document() {
        let document = document();
        let expected_open = [
            "朝天门",
            "东水门",
            "太平门",
            "储奇门",
            "金紫门",
            "南纪门",
            "通远门",
            "临江门",
            "千厮门",
        ];
        let expected_closed = [
            "翠微门",
            "太安门",
            "人和门",
            "凤凰门",
            "金汤门",
            "定远门",
            "洪崖门",
            "西水门",
        ];
        let mut open: Vec<&str> = document
            .gates
            .iter()
            .filter(|gate| gate.open)
            .map(|gate| gate.name_zh.as_str())
            .collect();
        let mut closed: Vec<&str> = document
            .gates
            .iter()
            .filter(|gate| !gate.open)
            .map(|gate| gate.name_zh.as_str())
            .collect();
        open.sort_unstable();
        closed.sort_unstable();
        let mut expected_open = expected_open;
        expected_open.sort_unstable();
        let mut expected_closed = expected_closed;
        expected_closed.sort_unstable();
        assert_eq!(open, expected_open);
        assert_eq!(closed, expected_closed);
        for gate in &document.gates {
            assert!(!gate.name_en.is_empty(), "{} has no English name", gate.id);
            assert!(!gate.name_pinyin.is_empty(), "{} has no pinyin", gate.id);
            assert!(
                document.district_row(&gate.district).is_some(),
                "{} names an unknown district",
                gate.id
            );
        }
    }

    #[test]
    fn every_gate_sits_on_the_wall_circuit() {
        let document = document();
        let wall = &document.wall.points;
        for gate in &document.gates {
            let point = [gate.pos[0], gate.pos[1]];
            let mut best = f32::INFINITY;
            for window in wall.windows(2) {
                let a = Vec2::new(window[0][0], window[0][1]);
                let b = Vec2::new(window[1][0], window[1][1]);
                let p = Vec2::new(point[0], point[1]);
                let delta = b - a;
                let t = ((p - a).dot(delta) / delta.length_squared().max(1.0e-6)).clamp(0.0, 1.0);
                best = best.min((a + delta * t - p).length());
            }
            assert!(best <= 1.0, "{} is {best} m off the circuit", gate.id);
        }
    }

    #[test]
    fn metamap_validates_with_sparse_ids_and_negative_chunks() {
        let document = document();
        let map = document.metamap();
        map.validate().expect("walled-city metamap must validate");
        assert_eq!(map.lanes.len(), document.streets.len());
        assert!(
            map.lanes.iter().map(|lane| lane.id).max().unwrap() >= LANE_ID_BASE,
            "lane ids must leave the dense 0..N range"
        );
        assert!(
            map.nodes.iter().map(|node| node.id).max().unwrap() >= NODE_ID_BASE,
            "node ids must leave the dense 0..N range"
        );
        assert!(
            map.lanes.iter().map(|lane| lane.id).min().unwrap() >= LANE_ID_BASE,
            "no lane may collide with a dense id"
        );
        assert!(
            map.chunks
                .iter()
                .any(|chunk| chunk.coord.cx < 0 || chunk.coord.cz < 0),
            "negative chunk coordinates must survive validation"
        );
        for lane in &map.lanes {
            assert!(
                map.node_position(lane.from_node).is_some(),
                "lane {} from_node is dangling",
                lane.id
            );
            assert!(
                map.node_position(lane.to_node).is_some(),
                "lane {} to_node is dangling",
                lane.id
            );
            assert!(
                map.lane(lane.id).is_some(),
                "lane {} is unfindable",
                lane.id
            );
        }
        assert_eq!(map.chunks.len(), document.chunks.len());
    }

    #[test]
    fn minimap_document_has_every_layer_and_index_entry() {
        let document = document();
        let (data, index) = document.minimap();
        assert_eq!(data.water.len(), 2);
        assert_eq!(data.wall.len(), 1);
        assert_eq!(data.blocks.len(), 225);
        assert_eq!(data.gates.len(), 17);
        assert_eq!(data.roads.len(), 446);
        assert_eq!(data.districts.len(), 183);
        assert!(
            data.markers.is_empty(),
            "the walled city has no ledger rows"
        );
        assert_eq!(index.chunk_ids.len(), 183);
        assert_eq!(index.lane_ids.len(), 446);
        assert_eq!(index.block_ids.len(), 225);
        assert_eq!(index.gate_ids.len(), 17);
        assert_eq!(index.district_ids.len(), 9, "three slice + six walled-city");
        assert_eq!(data.wall[0].points.len(), document.wall.points.len());
        assert!(data.gates.iter().all(|gate| !gate.name.is_empty()));
        // Every index id is unique: a duplicated row is not a dropped row.
        let unique = |ids: &[String]| {
            ids.iter().collect::<std::collections::BTreeSet<_>>().len() == ids.len()
        };
        assert!(unique(&index.chunk_ids));
        assert!(unique(&index.lane_ids));
        assert!(unique(&index.block_ids));
        assert!(unique(&index.gate_ids));
        assert!(unique(&index.district_ids));
    }

    #[test]
    fn bounds_cover_the_wall_blocks_and_gates() {
        let document = document();
        let (data, _) = document.minimap();
        let bounds = data.bounds().expect("walled city has geometry");
        let chunks = document.chunk_bounds();
        assert!(bounds.contains(chunks.min));
        assert!(bounds.contains(chunks.max));
        for gate in &data.gates {
            assert!(bounds.contains(gate.pos), "{} outside bounds", gate.name);
        }
        // Water is context, not extent: it must not widen the bounds.
        assert!(bounds.width() < 4_000.0);
        assert!(bounds.height() < 4_000.0);
    }

    #[test]
    fn overview_keeps_the_wall_and_all_gates_but_drops_detail() {
        let document = document();
        let (data, _) = document.minimap();
        let overview = document.overview();
        assert_eq!(overview.wall, data.wall, "the wall is a silhouette layer");
        assert_eq!(overview.gates, data.gates, "gates are navigation targets");
        assert_eq!(
            overview.districts.len(),
            183,
            "the walled city keeps its chunk mosaic instead of nine overlapping boxes"
        );
        assert!(
            overview
                .districts
                .iter()
                .all(|district| district.polygon.len() == 4),
            "each overview district is one chunk quad"
        );
        assert!(overview.blocks.is_empty());
        assert!(overview.buildings.is_empty());
        assert!(
            overview.roads.iter().all(|road| matches!(
                road.class,
                MinimapRoadClass::Highway | MinimapRoadClass::Arterial
            )),
            "overview kept a district road"
        );
        assert!(overview.roads.len() < data.roads.len());
        assert_eq!(overview.water.len(), data.water.len());
    }
}
