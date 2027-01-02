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

/// The v0.2.21 meta-navigation document for `chongqing_cbd`.
#[derive(Clone, Debug, Deserialize)]
pub struct CqNavDoc {
    /// Document schema version (1).
    pub schema_version: u32,
    /// Provenance string of the generating script's input.
    pub source: String,
    /// Drivable lanes, in metamap id order.
    pub drive_lanes: Vec<DriveLane>,
    /// Nodes referenced by at least one drive lane, id-sorted.
    pub drive_nodes: Vec<DriveNode>,
    /// Intersections that touch at least one drive lane, id-sorted.
    pub junctions: Vec<NavJunction>,
    /// Census the generator printed when it wrote the document.
    pub stats: NavStats,
}

/// One drivable lane of the slice road graph.
#[derive(Clone, Debug, Deserialize)]
pub struct DriveLane {
    /// Metamap lane id (unchanged from `metamap.json`).
    pub id: u32,
    /// Street the lane belongs to (Chinese OSM name).
    pub street_name: String,
    /// OSM-derived street class (`urban_main`, `side_street`, ...).
    pub class: String,
    /// Tail node of the directed lane.
    pub from_node: u32,
    /// Head node of the directed lane.
    pub to_node: u32,
    /// Carriageway width (m).
    pub width_m: f32,
    /// Posted speed limit (m/s).
    pub speed_limit_mps: f32,
    /// Centreline samples `[x, y, z]` in slice metres (river datum), copied
    /// from the metamap.
    pub control_points: Vec<[f32; 3]>,
    /// Lane count across the carriageway.
    pub lanes_total: u32,
    /// End-to-end grade that demoted the lane to an exception ramp, present
    /// only on lanes in the 12-20 % band (omitted at or under 12 %).
    #[serde(default)]
    pub demoted_from_grade: Option<f32>,
}

/// One node of the drivable road graph.
#[derive(Clone, Debug, Deserialize)]
pub struct DriveNode {
    /// Metamap node id (unchanged from `metamap.json`).
    pub id: u32,
    /// Slice-frame position `[x, y, z]` in metres (river datum).
    pub pos: [f32; 3],
}

/// One drivable junction: an intersection that touches a drive lane.
#[derive(Clone, Debug, Deserialize)]
pub struct NavJunction {
    /// Metamap intersection id (unchanged from `metamap.json`).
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
/// east-west) so the traffic layer has something to stop for; the 9
/// intersections the metamap authored with lights are flagged via
/// [`SignalInfo::authored`].
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct SignalInfo {
    /// Phases per cycle (2: one per crossing direction pair).
    pub phases: u32,
    /// Full cycle length (s).
    pub cycle_secs: f32,
    /// Cycle offset (s), `(id * 7) % 24`, so neighbours do not switch in step.
    pub offset_secs: f32,
    /// `true` when the metamap authored a real traffic light here.
    pub authored: bool,
}

/// Census the generator printed when it wrote the document.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct NavStats {
    /// Lanes in the source metamap.
    pub lanes_total: u32,
    /// Lanes kept as drivable.
    pub drive_lanes: u32,
    /// Nodes referenced by at least one drive lane.
    pub drive_nodes: u32,
    /// Junctions touching at least one drive lane.
    pub junctions: u32,
    /// Kept lanes flagged `demoted_from_grade` (the 12-20 % band).
    pub demoted_lanes: u32,
    /// Road lanes dropped by the 20 % cap.
    pub excluded_over_grade: u32,
    /// Lanes dropped for not being `lane_kind == "road"` (stair alleys, ...).
    pub excluded_non_road: u32,
    /// Summed 3D centreline length of the kept lanes (m).
    pub total_drive_length_m: f32,
}

/// End-to-end grade of a lane: `|dy| / horizontal_dist`, first to last
/// control point — the same measure `tools/gen_cq_nav.py` filters on.
fn lane_grade(lane: &DriveLane) -> f32 {
    let first = lane.control_points[0];
    let last = lane.control_points[lane.control_points.len() - 1];
    let dy = (last[1] - first[1]).abs();
    let horizontal = ((last[0] - first[0]).powi(2) + (last[2] - first[2]).powi(2)).sqrt();
    if horizontal <= 1e-9 {
        0.0
    } else {
        dy / horizontal
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    /// Largest connected component of the drive graph, by node count.
    ///
    /// The drive lanes are undirected edges between their endpoint nodes;
    /// every metamap junction sits on a single node, so junction membership
    /// adds no connection the endpoints do not already carry.
    fn largest_component_size(doc: &CqNavDoc) -> (usize, usize) {
        let mut adjacency: HashMap<u32, Vec<u32>> = HashMap::new();
        for node in &doc.drive_nodes {
            adjacency.entry(node.id).or_default();
        }
        for lane in &doc.drive_lanes {
            adjacency
                .entry(lane.from_node)
                .or_default()
                .push(lane.to_node);
            adjacency
                .entry(lane.to_node)
                .or_default()
                .push(lane.from_node);
        }
        let total = adjacency.len();
        let mut seen: HashSet<u32> = HashSet::new();
        let mut largest = 0usize;
        for start in adjacency.keys().copied().collect::<Vec<_>>() {
            if seen.contains(&start) {
                continue;
            }
            let mut stack = vec![start];
            seen.insert(start);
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
        (largest, total)
    }

    /// Census: 156 lanes survive the 20 % cap and none of them exceeds it.
    #[test]
    fn drive_lane_census_stays_under_the_grade_cap() {
        let doc = nav_doc();
        assert!(
            doc.drive_lanes.len() > 150,
            "drive lane census collapsed: only {} lanes kept (metamap has {})",
            doc.drive_lanes.len(),
            doc.stats.lanes_total
        );
        for lane in &doc.drive_lanes {
            let grade = lane_grade(lane);
            assert!(
                grade <= 0.2001,
                "drive lane {} ({}) grade {} exceeds the 0.20 cap",
                lane.id,
                lane.street_name,
                grade
            );
        }
        assert_eq!(
            doc.drive_lanes.len() as u32,
            doc.stats.drive_lanes,
            "stats census disagrees with the lane list"
        );
    }

    /// Every drive lane endpoint is a published drive node.
    #[test]
    fn drive_lanes_reference_published_nodes() {
        let doc = nav_doc();
        let nodes: HashSet<u32> = doc.drive_nodes.iter().map(|node| node.id).collect();
        assert_eq!(
            nodes.len(),
            doc.drive_nodes.len(),
            "duplicate drive node ids"
        );
        for lane in &doc.drive_lanes {
            assert!(
                nodes.contains(&lane.from_node) && nodes.contains(&lane.to_node),
                "drive lane {} ({}) references a node outside drive_nodes: {} -> {}",
                lane.id,
                lane.street_name,
                lane.from_node,
                lane.to_node
            );
        }
    }

    /// Junction turn coverage.
    ///
    /// The document carries no `allowed_turns` data yet, so the planner must
    /// treat the turn set at each junction as the implicit all-pairs set:
    /// every incoming drive lane may enter every outgoing drive lane. This
    /// test pins that assumption — while both lists are the only turn data a
    /// junction has, a junction that feeds traffic both ways must list at
    /// least one lane on each side, and the all-pairs turn count must be
    /// positive. If `allowed_turns` ever land in the schema, replace this
    /// with a real per-pair check.
    #[test]
    fn junctions_carry_the_implicit_all_pairs_turn_set() {
        let doc = nav_doc();
        let mut both_sided = 0usize;
        for junction in &doc.junctions {
            assert!(
                !junction.incoming_drive_lanes.is_empty()
                    || !junction.outgoing_drive_lanes.is_empty(),
                "junction {} touches drive lanes but lists none",
                junction.id
            );
            if !junction.incoming_drive_lanes.is_empty()
                && !junction.outgoing_drive_lanes.is_empty()
            {
                both_sided += 1;
                assert!(
                    junction.incoming_drive_lanes.len() * junction.outgoing_drive_lanes.len() > 0,
                    "junction {} has an empty implicit turn set",
                    junction.id
                );
            }
        }
        assert!(
            both_sided > 0,
            "no junction feeds traffic both ways; the all-pairs turn assumption is vacuous"
        );
    }

    /// Graph connectivity.
    ///
    /// The v0.2.21 roadmap's eventual gate is one drivable network holding
    /// >= 80 % of the drive nodes, but on the committed metamap that gate
    /// cannot be met yet: the 20 % cap is exactly what cuts the hillside
    /// terraces apart, and the reconnecting ramps are the over-cap lanes this
    /// phase excludes (they return as foot-route connectors later). The
    /// drivable graph therefore spans 17 components today, and this test pins
    /// the measured floor instead — large enough to catch a regeneration that
    /// sheds a major piece of the network, honest about the 80 % target it
    /// still falls short of.
    #[test]
    fn drive_graph_keeps_its_largest_component() {
        let doc = nav_doc();
        let (largest, total) = largest_component_size(doc);
        let percent = 100.0 * largest as f32 / total as f32;
        assert!(
            percent >= 30.0,
            "largest drive component {largest} of {total} drive nodes ({percent:.1} %) \
             fell below the 30 % authoring floor; the roadmaps' 80 % connected-network \
             gate still awaits the foot/ramp connector phase"
        );
    }
}
