//! The v0.2.21 meta-navigation document for chongqing_cbd (`nav_v0221.json`).
//!
//! [`geography_cq`] embeds the full OSM-derived slice road graph, but six of
//! its ten lanes are stair alleys and hillside ramps: 172 of the 610 lanes
//! climb at more than 20 % end to end. This module embeds the drivable subset
//! instead — the document `tools/gen_cq_nav.py` distils from the metamap — so
//! traffic and pedestrian planners can route over lanes a car can actually
//! climb without re-reading the stairs. It is data only: nothing here is wired
//! into gameplay yet (that is a later phase of the v0.2.21 plan).
//!
//! Document shape (`schema_version` 1, source `metamap.json v0.2.21`):
//!
//! * [`CqNavDoc::drive_lanes`] — only `lane_kind == "road"` lanes whose
//!   end-to-end grade `|dy| / horizontal_dist` is at or under the 20 % cap
//!   ([`geography_cq`] keeps the whole graph; over-cap lanes return as foot
//!   routes in a later phase, never in this file). Lanes in the 12–20 % band
//!   are the roadmap's "hard exception on short ramps" and carry
//!   [`DriveLane::demoted_from_grade`]; lanes at or under the 12 %
//!   drivability cap omit the field.
//! * [`CqNavDoc::drive_nodes`] — every node at least one drive lane touches.
//! * [`CqNavDoc::junctions`] — every intersection touching at least one drive
//!   lane, with drive-lane-filtered incoming/outgoing lists and a default
//!   two-phase signal (24 s cycle, `(id*7) % 24` offset) on every drivable
//!   junction; [`SignalInfo::authored`] marks the 9 intersections the metamap
//!   gave a real traffic light.
//!
//! The census tests at the bottom pin the document's contract: no over-cap
//! drive lane, intact node references, junction turn coverage and the measured
//! drivable connectivity floor.
#![allow(dead_code)]

use std::sync::OnceLock;

use serde::Deserialize;

/// Embedded navigation document (`tools/gen_cq_nav.py`).
const CQ_NAV_JSON: &str = include_str!("../../../../assets/maps/chongqing_cbd/nav_v0221.json");

/// The parsed navigation document, validated once at first use.
pub fn nav_doc() -> &'static CqNavDoc {
    static DOC: OnceLock<CqNavDoc> = OnceLock::new();
    DOC.get_or_init(|| {
        serde_json::from_str(CQ_NAV_JSON)
            .expect("assets/maps/chongqing_cbd/nav_v0221.json must stay schema-valid")
    })
}

/// The v0.4.1 navigation document for `chongqing_cbd`.
///
/// Distilled from the committed street document (`streets_v012.json`) plus the
/// authored corridor links (`street_links_v041.json`), not from the metamap:
/// the two projections of the same OSM nodes carry different elevations, so a
/// metamap-derived graph could not be welded back onto the road the player
/// walks on.
#[derive(Clone, Debug, Deserialize)]
pub struct CqNavDoc {
    /// Document schema version (2).
    pub schema_version: u32,
    /// Provenance string: which documents were distilled and to which policy.
    pub source: String,
    /// Frame and datum the positions are published in.
    pub frame: String,
    /// Drivable lanes, id-sorted.
    pub drive_lanes: Vec<DriveLane>,
    /// Walkable lanes, id-sorted: every walk section, flights included.
    #[serde(default)]
    pub walk_lanes: Vec<WalkLane>,
    /// Nodes referenced by at least one lane, id-sorted.
    pub drive_nodes: Vec<DriveNode>,
    /// Intersections that touch at least one drive lane, id-sorted.
    pub junctions: Vec<NavJunction>,
    /// Census the generator printed when it wrote the document.
    pub stats: NavStats,
}

/// One drivable lane of the slice road graph.
#[derive(Clone, Debug, Deserialize)]
pub struct DriveLane {
    /// Lane id.
    pub id: u32,
    /// Street the lane belongs to (Chinese OSM name).
    pub street_name: String,
    /// Street class (`boulevard`, `urban_main`, `side_street`, `ramp`).
    pub class: String,
    /// Tail node of the directed lane.
    pub from_node: u32,
    /// Head node of the directed lane.
    pub to_node: u32,
    /// Carriageway width (m).
    pub width_m: f32,
    /// Posted speed limit (m/s).
    pub speed_limit_mps: f32,
    /// Centreline `[x, y, z]` in slice metres (river datum), grade-profiled to
    /// the 0.12 target so the lane sits inside the 0.20 drive cap.
    pub control_points: Vec<[f32; 3]>,
    /// Lane count across the carriageway.
    pub lanes_total: u32,
    /// Plan length (m).
    #[serde(default)]
    pub length_m: f32,
    /// Direction of the underlying way (`two_way`, `forward`, `backward`).
    #[serde(default)]
    pub oneway: String,
    /// Worst authored (baked) grade window, before profiling. Present on every
    /// lane so the audit can report what the DEM claimed.
    #[serde(default)]
    pub authored_worst_grade: Option<f32>,
    /// Worst grade window after profiling (always inside the cap).
    #[serde(default)]
    pub profiled_worst_grade: Option<f32>,
    /// Authored grade that had to be profiled into the cap: present only on the
    /// lanes the committed DEM made un-drivable (沧白路 carried 30.6 % here).
    #[serde(default)]
    pub demoted_from_grade: Option<f32>,
}

/// One walkable lane: a section the pedestrian graph may cross.
#[derive(Clone, Debug, Deserialize)]
pub struct WalkLane {
    /// Lane id, unique across both graphs.
    pub id: u32,
    /// Street name.
    pub street_name: String,
    /// Lane class (`foot`, `stairs`, `side_street`, ...).
    pub class: String,
    /// Tail node.
    pub from_node: u32,
    /// Head node.
    pub to_node: u32,
    /// Lane width (m).
    pub width_m: f32,
    /// Plan length (m).
    #[serde(default)]
    pub length_m: f32,
    /// Centreline `[x, y, z]` in slice metres (river datum).
    pub control_points: Vec<[f32; 3]>,
    /// `true` when the lane is an authored flight: one control point per riser.
    #[serde(default)]
    pub stairs: bool,
    /// Authored layer of the underlying section.
    #[serde(default)]
    pub layer: i32,
    /// Street document section the lane was distilled from.
    #[serde(default)]
    pub section_id: String,
}

/// One node of the road graph.
#[derive(Clone, Debug, Deserialize)]
pub struct DriveNode {
    /// Node id.
    pub id: u32,
    /// Slice-frame position `[x, y, z]` in metres (river datum).
    pub pos: [f32; 3],
    /// Connected component of the drive graph.
    #[serde(default)]
    pub component: u32,
    /// Connected component of the walk graph.
    #[serde(default)]
    pub walk_component: u32,
}

/// One drivable junction: an intersection that touches a drive lane.
#[derive(Clone, Debug, Deserialize)]
pub struct NavJunction {
    /// Junction node id.
    pub id: u32,
    /// Junction centre `[x, y, z]` in slice metres (river datum).
    pub center: [f32; 3],
    /// Junction mouth radius (m).
    pub radius_m: f32,
    /// Drive lanes ending at the junction.
    pub incoming_drive_lanes: Vec<u32>,
    /// Drive lanes leaving the junction.
    pub outgoing_drive_lanes: Vec<u32>,
    /// Signal model at the junction mouth.
    pub signal: SignalInfo,
}

/// The signal model at one junction.
///
/// Every drivable junction carries a default two-phase signal (north-south /
/// east-west) so the traffic layer has something to stop for. No signal is
/// authored yet: `authored` is `false` everywhere the generator wrote.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct SignalInfo {
    /// Phases per cycle (2: one per crossing direction pair).
    pub phases: u32,
    /// Full cycle length (s).
    pub cycle_secs: f32,
    /// Cycle offset (s), `(id * 7) % 24`, so neighbours do not switch in step.
    pub offset_secs: f32,
    /// `true` when a real traffic light was authored here.
    pub authored: bool,
}

/// Census the generator printed when it wrote the document.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct NavStats {
    /// Street-document sections the graph was distilled from.
    #[serde(default)]
    pub sections: u32,
    /// Lanes kept as drivable (both directions of a two-way way counted twice).
    pub drive_lanes: u32,
    /// Walkable lanes, flights included.
    #[serde(default)]
    pub walk_lanes: u32,
    /// Nodes referenced by at least one lane.
    pub drive_nodes: u32,
    /// Junctions touching at least one drive lane.
    pub junctions: u32,
    /// Kept lanes whose authored grade had to be profiled into the cap.
    pub demoted_lanes: u32,
    /// Flight sections kept walk-only (authored `material = stairs`).
    #[serde(default)]
    pub excluded_stair_sections: u32,
    /// Walk lanes that are flights.
    #[serde(default)]
    pub stair_walk_lanes: u32,
    /// Summed 3D centreline length of the kept lanes (m).
    pub total_drive_length_m: f32,
    /// Connected components of the drive graph.
    #[serde(default)]
    pub drive_components: u32,
    /// Connected components of the walk graph.
    #[serde(default)]
    pub walk_components: u32,
    /// Nodes in the largest drive component.
    #[serde(default)]
    pub largest_drive_component_nodes: u32,
    /// Nodes in the largest walk component.
    #[serde(default)]
    pub largest_walk_component_nodes: u32,
}

/// Steepest node pair of a published centreline, the way `grade_spans` measures
/// a span: vertical rise over the plan run between consecutive nodes.
pub fn centreline_worst_grade(points: &[[f32; 3]]) -> f32 {
    let mut worst = 0.0f32;
    for pair in points.windows(2) {
        let run = ((pair[1][0] - pair[0][0]).powi(2) + (pair[1][2] - pair[0][2]).powi(2)).sqrt();
        if run <= 1e-6 {
            continue;
        }
        worst = worst.max((pair[1][1] - pair[0][1]).abs() / run);
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    /// Drive-graph adjacency: undirected lane endpoints.
    fn adjacency(lanes: &[(u32, u32)], nodes: &[DriveNode]) -> HashMap<u32, Vec<u32>> {
        let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
        for node in nodes {
            out.entry(node.id).or_default();
        }
        for &(from, to) in lanes {
            out.entry(from).or_default().push(to);
            out.entry(to).or_default().push(from);
        }
        out
    }

    fn largest_component(adjacency: &HashMap<u32, Vec<u32>>) -> usize {
        let mut seen: HashSet<u32> = HashSet::new();
        let mut largest = 0usize;
        for start in adjacency.keys().copied().collect::<Vec<_>>() {
            if !seen.insert(start) {
                continue;
            }
            let mut stack = vec![start];
            let mut size = 0usize;
            while let Some(node) = stack.pop() {
                size += 1;
                for next in &adjacency[&node] {
                    if seen.insert(*next) {
                        stack.push(*next);
                    }
                }
            }
            largest = largest.max(size);
        }
        largest
    }

    fn component_of(adjacency: &HashMap<u32, Vec<u32>>, start: u32) -> HashSet<u32> {
        let mut seen: HashSet<u32> = HashSet::new();
        let mut stack = vec![start];
        seen.insert(start);
        while let Some(node) = stack.pop() {
            for next in &adjacency[&node] {
                if seen.insert(*next) {
                    stack.push(*next);
                }
            }
        }
        seen
    }

    /// Nearest published node to a plan position.
    fn node_near(doc: &CqNavDoc, x: f32, z: f32) -> u32 {
        doc.drive_nodes
            .iter()
            .min_by(|a, b| {
                let da = (a.pos[0] - x).powi(2) + (a.pos[2] - z).powi(2);
                let db = (b.pos[0] - x).powi(2) + (b.pos[2] - z).powi(2);
                da.partial_cmp(&db).unwrap()
            })
            .expect("the document publishes nodes")
            .id
    }

    #[test]
    fn drive_lane_census_stays_under_the_grade_cap() {
        let doc = nav_doc();
        assert_eq!(doc.schema_version, 2);
        assert_eq!(doc.drive_lanes.len() as u32, doc.stats.drive_lanes);
        assert_eq!(doc.walk_lanes.len() as u32, doc.stats.walk_lanes);
        assert!(
            doc.drive_lanes.len() > 600,
            "the distilled drive graph must cover the slice, got {}",
            doc.drive_lanes.len()
        );
        for lane in &doc.drive_lanes {
            let profiled = centreline_worst_grade(&lane.control_points);
            assert!(
                profiled <= 0.20 + 1e-4,
                "lane {} ({}) profiles to {:.3}, above the 0.20 drive cap",
                lane.id,
                lane.street_name,
                profiled
            );
        }
        // 沧白路 carried a 30.6 % window in the baked document; it must be here,
        // profiled, and flagged as demoted rather than dropped.
        let cangbai: Vec<&DriveLane> = doc
            .drive_lanes
            .iter()
            .filter(|lane| lane.street_name == "沧白路")
            .collect();
        assert!(!cangbai.is_empty(), "沧白路 must stay in the drive graph");
        assert!(
            cangbai
                .iter()
                .any(|lane| lane.demoted_from_grade.unwrap_or(0.0) > 0.25),
            "沧白路's authored 30 % window must be reported, not hidden"
        );
    }

    #[test]
    fn walk_lanes_carry_the_flight_and_foot_cap() {
        let doc = nav_doc();
        let stairs: Vec<&WalkLane> = doc.walk_lanes.iter().filter(|lane| lane.stairs).collect();
        assert_eq!(stairs.len() as u32, doc.stats.stair_walk_lanes);
        assert_eq!(
            stairs.len(),
            1,
            "the authored 洪崖洞 flight is the only flight"
        );
        let flight = stairs[0];
        assert_eq!(flight.section_id, "s:link:hyd-stair");
        assert!(
            flight.control_points.len() > 300,
            "a flight publishes one control point per riser, got {}",
            flight.control_points.len()
        );
        assert!(
            centreline_worst_grade(&flight.control_points) > 0.35,
            "every riser must stay steeper than the foot cap or it is a ramp"
        );
        for lane in &doc.walk_lanes {
            if lane.stairs {
                continue;
            }
            let worst = centreline_worst_grade(&lane.control_points);
            assert!(
                worst <= 0.35 + 1e-4,
                "walk lane {} ({}) runs at {:.3}, above the 0.35 foot cap",
                lane.id,
                lane.street_name,
                worst
            );
        }
    }

    #[test]
    fn drive_lanes_reference_published_nodes() {
        let doc = nav_doc();
        assert_eq!(
            doc.drive_nodes.len() as u32,
            doc.stats.drive_nodes,
            "every published node must be counted"
        );
        let ids: HashSet<u32> = doc.drive_nodes.iter().map(|node| node.id).collect();
        for lane in &doc.drive_lanes {
            assert!(
                ids.contains(&lane.from_node),
                "lane {} leaves unpublished node {}",
                lane.id,
                lane.from_node
            );
            assert!(
                ids.contains(&lane.to_node),
                "lane {} reaches unpublished node {}",
                lane.id,
                lane.to_node
            );
            assert!(
                lane.control_points.len() >= 2,
                "lane {} has no spine",
                lane.id
            );
        }
        for lane in &doc.walk_lanes {
            assert!(
                ids.contains(&lane.from_node) && ids.contains(&lane.to_node),
                "walk lane {} references a node the document does not publish",
                lane.id
            );
        }
    }

    #[test]
    fn junctions_carry_the_implicit_all_pairs_turn_set() {
        let doc = nav_doc();
        assert_eq!(doc.junctions.len() as u32, doc.stats.junctions);
        assert!(!doc.junctions.is_empty());
        for junction in &doc.junctions {
            assert!(
                !junction.incoming_drive_lanes.is_empty()
                    || !junction.outgoing_drive_lanes.is_empty(),
                "junction {} carries no lane",
                junction.id
            );
            for lane in junction
                .incoming_drive_lanes
                .iter()
                .chain(junction.outgoing_drive_lanes.iter())
            {
                assert!(
                    doc.drive_lanes.iter().any(|entry| entry.id == *lane),
                    "junction {} references unknown lane {}",
                    junction.id,
                    lane
                );
            }
            assert_eq!(junction.signal.phases, 2);
            assert!(junction.signal.cycle_secs > 0.0);
        }
    }

    #[test]
    fn drive_graph_keeps_its_largest_component() {
        let doc = nav_doc();
        let lanes: Vec<(u32, u32)> = doc
            .drive_lanes
            .iter()
            .map(|lane| (lane.from_node, lane.to_node))
            .collect();
        let graph = adjacency(&lanes, &doc.drive_nodes);
        let largest = largest_component(&graph);
        assert_eq!(largest as u32, doc.stats.largest_drive_component_nodes);
        assert!(
            largest * 10 >= doc.drive_nodes.len() * 9,
            "the drive graph must keep one dominant component: {largest}/{}",
            doc.drive_nodes.len()
        );
    }

    /// The corridor acceptance: 解放碑 monument → 沧白路 → 嘉陵江滨江路 →
    /// 洪崖洞 is one component in both graphs.
    ///
    /// Before v0.4.1 these were four separate graphs: the monument and 沧白路 sat
    /// in the web-projected main component, 嘉陵江滨江路's riverside stretch in a
    /// `layer +1` island the welder could not reach, the 千厮门大桥 abutment 28.8 m
    /// off the road it lands beside, and the 洪崖洞 river landing unreachable from
    /// 沧白路 by any committed way.
    #[test]
    fn monument_reaches_hongyadong_in_both_graphs() {
        let doc = nav_doc();
        let monument = node_near(doc, 384.0, 448.0);
        let cangbai = node_near(doc, 474.18, 233.601);
        let riverside = node_near(doc, 518.24, 111.327);
        let xanmen = node_near(doc, 639.9, 94.8);
        let landing = node_near(doc, 416.08, 147.308);

        let drive_lanes: Vec<(u32, u32)> = doc
            .drive_lanes
            .iter()
            .map(|lane| (lane.from_node, lane.to_node))
            .collect();
        let walk_lanes: Vec<(u32, u32)> = doc
            .walk_lanes
            .iter()
            .map(|lane| (lane.from_node, lane.to_node))
            .collect();
        let drive = adjacency(&drive_lanes, &doc.drive_nodes);
        let walk = adjacency(&walk_lanes, &doc.drive_nodes);

        let drive_component = component_of(&drive, monument);
        for (label, node) in [
            ("沧白路", cangbai),
            ("嘉陵江滨江路", riverside),
            ("千厮门大桥桥头", xanmen),
            ("洪崖洞河岸", landing),
        ] {
            assert!(
                drive_component.contains(&node),
                "drive graph: monument cannot reach {label} (node {node})"
            );
        }
        let walk_component = component_of(&walk, monument);
        for (label, node) in [
            ("沧白路", cangbai),
            ("嘉陵江滨江路", riverside),
            ("洪崖洞河岸", landing),
        ] {
            assert!(
                walk_component.contains(&node),
                "walk graph: monument cannot reach {label} (node {node})"
            );
        }
    }
}
