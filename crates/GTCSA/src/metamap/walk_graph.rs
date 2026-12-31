//! Shared pedestrian walk graph for the v0.2.6 city graph.
//!
//! The traffic adapters own the drivable sampled run; this module is its
//! pedestrian counterpart. It reads the **runtime** W0 spine document (the same
//! asset the importer consumes), keeps every pedestrian `walk` / `stair` /
//! `ramp` edge, and builds a directed graph that a route planner can query:
//!
//! * nodes keep their authored level (`ground`, `terrace`, `arcade`, `upper`);
//! * cross-level edges are only the authored stairs and ramps, never an XZ
//!   proximity guess;
//! * every edge carries a [`LaneRun`] sampled from its `controls_x_y_z_m`, so a
//!   walk distance and pose use the same cumulative 3D arc length as traffic;
//! * upper-deck doors are explicit records attached to the reachable `arcade`
//!   and `upper` landings;
//! * one authored pedestrian return loop closes the P1 arcade circuit at ground
//!   level, so an upper-deck visit can always return the way a pedestrian
//!   would.
//!
//! The graph is deliberately independent of vehicle lanes. A walker never
//! inherits a road lane, and a car never gets a pedestrian shortcut.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use glam::Vec3;
use serde::Deserialize;

use crate::metamap::traffic_ai::{LaneRun, SurfaceId};

const PLAN_SPINES_TEXT: &str =
    include_str!("../../../../assets/maps/hk_downtown/plan_v0217/spines.json");

/// Authored pedestrian return loop that closes the P1 arcade circuit at ground
/// level. The arcade itself is reached only through the two authored stairs.
pub const P1_GROUND_RETURN_ID: &str = "hk026:edge:p1_ground_return";

/// Level of a walk node, ordered from the street up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WalkLevel {
    Ground,
    Terrace,
    Arcade,
    Upper,
}

impl WalkLevel {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ground" => Some(Self::Ground),
            "terrace" => Some(Self::Terrace),
            "arcade" => Some(Self::Arcade),
            "upper" => Some(Self::Upper),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ground => "ground",
            Self::Terrace => "terrace",
            Self::Arcade => "arcade",
            Self::Upper => "upper",
        }
    }

    pub const fn is_upper(self) -> bool {
        matches!(self, Self::Arcade | Self::Upper)
    }
}

/// How a walk edge may be traversed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkTraversal {
    Walk,
    Stair,
    Ramp,
}

impl WalkTraversal {
    pub fn parse(mode: &str) -> Option<Self> {
        match mode {
            "walk" => Some(Self::Walk),
            "stair" => Some(Self::Stair),
            "ramp" => Some(Self::Ramp),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Walk => "walk",
            Self::Stair => "stair",
            Self::Ramp => "ramp",
        }
    }

    /// Stairs and ramps are the only edges allowed to change level.
    pub const fn changes_level(self) -> bool {
        matches!(self, Self::Stair | Self::Ramp)
    }
}

/// One walkable node: a landing, a portal, a junction or an upper-deck door.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkNode {
    pub key: String,
    pub pos: Vec3,
    pub level: WalkLevel,
    pub kind: String,
}

/// An explicit door on an upper deck.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkDoor {
    pub id: String,
    pub node: usize,
    pub edge: usize,
    pub level: WalkLevel,
    pub pos: Vec3,
    pub surface: SurfaceId,
}

/// One directed pedestrian edge with its sampled run.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkEdge {
    pub id: String,
    pub from: usize,
    pub to: usize,
    pub traversal: WalkTraversal,
    pub run: LaneRun,
    /// True for the adapter-authored P1 ground return loop.
    pub adapter: bool,
}

/// Directed pedestrian graph over the W0 spine document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WalkGraph {
    nodes: Vec<WalkNode>,
    edges: Vec<WalkEdge>,
    outgoing: Vec<Vec<usize>>,
    incoming: Vec<Vec<usize>>,
    doors: Vec<WalkDoor>,
}

impl WalkGraph {
    /// Builds the graph from the committed W0 spine asset at compile time.
    pub fn from_plan_spines() -> Self {
        static CACHE: OnceLock<WalkGraph> = OnceLock::new();
        CACHE.get_or_init(Self::compile).clone()
    }

    fn compile() -> Self {
        let document: SpineDocument =
            serde_json::from_str(PLAN_SPINES_TEXT).expect("W0 spine document must parse");
        let mut nodes = Vec::with_capacity(document.nodes.len());
        let mut index: BTreeMap<String, usize> = BTreeMap::new();
        for node in &document.nodes {
            if node.pos.iter().any(|value| !value.is_finite()) {
                continue;
            }
            let Some(level) = WalkLevel::parse(&node.level) else {
                continue;
            };
            index.insert(node.id.clone(), nodes.len());
            nodes.push(WalkNode {
                key: node.id.clone(),
                pos: Vec3::from(node.pos),
                level,
                kind: node.kind.clone(),
            });
        }
        let mut graph = Self {
            outgoing: vec![Vec::new(); nodes.len()],
            incoming: vec![Vec::new(); nodes.len()],
            nodes,
            ..Self::default()
        };
        for edge in &document.edges {
            let Some(traversal) = WalkTraversal::parse(&edge.mode) else {
                continue;
            };
            if !edge.traversal_mask.is_empty()
                && !edge
                    .traversal_mask
                    .iter()
                    .any(|mask| mask == "pedestrian" || mask == "foot")
            {
                continue;
            }
            let (Some(&from), Some(&to)) = (index.get(&edge.from_node), index.get(&edge.to_node))
            else {
                continue;
            };
            // A level change is only legal on an authored stair or ramp.
            if graph.nodes[from].level != graph.nodes[to].level && !traversal.changes_level() {
                continue;
            }
            if edge.controls_x_y_z_m.len() < 2 {
                continue;
            }
            let points: Vec<Vec3> = edge
                .controls_x_y_z_m
                .iter()
                .copied()
                .map(Vec3::from)
                .collect();
            let run = LaneRun::from_polyline(points.clone(), &edge.surface);
            graph.push_edge(WalkEdge {
                id: edge.id.clone(),
                from,
                to,
                traversal,
                run: run.clone(),
                adapter: false,
            });
            // Pedestrian walks, stairs and ramps are traversable in both
            // directions; the W0 record stores one canonical run.
            let reversed: Vec<Vec3> = points.iter().rev().copied().collect();
            graph.push_edge(WalkEdge {
                id: format!("{}@reverse", edge.id),
                from: to,
                to: from,
                traversal,
                run: LaneRun::from_polyline(reversed, &edge.surface),
                adapter: false,
            });
        }
        graph.add_ground_return(&index, &document);
        graph.add_upper_doors();
        graph
    }

    fn push_edge(&mut self, edge: WalkEdge) {
        let index = self.edges.len();
        self.incoming[edge.to].push(index);
        self.outgoing[edge.from].push(index);
        self.edges.push(edge);
    }

    /// Authors the P1 ground-level return loop that closes the arcade circuit.
    fn add_ground_return(&mut self, index: &BTreeMap<String, usize>, document: &SpineDocument) {
        let (Some(&east), Some(&west)) = (
            index.get("hk026:node:p1_stair_east@end"),
            index.get("hk026:node:p1_stair_west@start"),
        ) else {
            return;
        };
        // Only author the loop when both landings really are ground-level and
        // the asset does not already provide an explicit edge between them.
        if self.nodes[east].level != WalkLevel::Ground
            || self.nodes[west].level != WalkLevel::Ground
        {
            return;
        }
        if document.edges.iter().any(|edge| {
            edge.from_node == "hk026:node:p1_stair_east@end"
                && edge.to_node == "hk026:node:p1_stair_west@start"
        }) {
            return;
        }
        let east_pos = self.nodes[east].pos;
        let west_pos = self.nodes[west].pos;
        let points = vec![
            east_pos,
            Vec3::new(330.0, 0.1, 118.0),
            Vec3::new(298.0, 0.1, 58.0),
            Vec3::new(220.0, 0.1, 22.0),
            west_pos,
        ];
        let run = LaneRun::from_polyline(points.clone(), P1_GROUND_RETURN_ID);
        let reversed: Vec<Vec3> = points.iter().rev().copied().collect();
        let back = LaneRun::from_polyline(reversed, P1_GROUND_RETURN_ID);
        for (from, to, suffix, geometry) in [(east, west, "east", run), (west, east, "west", back)]
        {
            self.push_edge(WalkEdge {
                id: format!("{P1_GROUND_RETURN_ID}@{suffix}"),
                from,
                to,
                traversal: WalkTraversal::Walk,
                run: geometry,
                adapter: true,
            });
        }
    }

    /// Records a door for every upper-deck landing that is served by an edge.
    fn add_upper_doors(&mut self) {
        let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
        for (edge_index, edge) in self.edges.iter().enumerate() {
            for node in [edge.from, edge.to] {
                if !self.nodes[node].level.is_upper() {
                    continue;
                }
                if seen.contains_key(&node) {
                    continue;
                }
                seen.insert(node, edge_index);
                let surface = edge.run.surface_at(edge.run.length() * 0.5);
                let id = format!("{}:door", self.nodes[node].key);
                self.doors.push(WalkDoor {
                    id,
                    node,
                    edge: edge_index,
                    level: self.nodes[node].level,
                    pos: self.nodes[node].pos,
                    surface,
                });
            }
        }
        // Keep the door list independent of edge insertion order.
        self.doors.sort_by(|a, b| a.id.cmp(&b.id));
    }

    pub fn nodes(&self) -> &[WalkNode] {
        &self.nodes
    }

    pub fn edges(&self) -> &[WalkEdge] {
        &self.edges
    }

    pub fn doors(&self) -> &[WalkDoor] {
        &self.doors
    }

    pub fn node(&self, id: usize) -> Option<&WalkNode> {
        self.nodes.get(id)
    }

    pub fn edge(&self, id: usize) -> Option<&WalkEdge> {
        self.edges.get(id)
    }

    pub fn node_by_key(&self, key: &str) -> Option<usize> {
        self.nodes.iter().position(|node| node.key == key)
    }

    fn successors(&self, node: usize) -> Vec<usize> {
        let mut edges = self.outgoing.get(node).cloned().unwrap_or_default();
        edges.sort_by(|a, b| {
            self.edges[*a]
                .id
                .cmp(&self.edges[*b].id)
                .then_with(|| a.cmp(b))
        });
        edges
    }

    /// Deterministic breadth-first route between two walk nodes.
    ///
    /// Returns the node sequence including both endpoints, or `None` when the
    /// pedestrian graph is disconnected.
    pub fn route(&self, from: usize, to: usize) -> Option<Vec<usize>> {
        if from >= self.nodes.len() || to >= self.nodes.len() {
            return None;
        }
        if from == to {
            return Some(vec![from]);
        }
        let mut previous: Vec<Option<usize>> = vec![None; self.nodes.len()];
        let mut queue = std::collections::VecDeque::new();
        let mut visited = vec![false; self.nodes.len()];
        visited[from] = true;
        queue.push_back(from);
        while let Some(node) = queue.pop_front() {
            for edge in self.successors(node) {
                let next = self.edges[edge].to;
                if visited[next] {
                    continue;
                }
                visited[next] = true;
                previous[next] = Some(node);
                if next == to {
                    let mut path = vec![to];
                    let mut cursor = to;
                    while let Some(parent) = previous[cursor] {
                        path.push(parent);
                        cursor = parent;
                    }
                    path.reverse();
                    return Some(path);
                }
                queue.push_back(next);
            }
        }
        None
    }

    /// Route between two stable node keys.
    pub fn route_keys(&self, from: &str, to: &str) -> Option<Vec<usize>> {
        self.route(self.node_by_key(from)?, self.node_by_key(to)?)
    }
}

#[derive(Deserialize)]
struct SpineDocument {
    #[serde(default)]
    nodes: Vec<SpineNode>,
    #[serde(default)]
    edges: Vec<SpineEdge>,
}

#[derive(Deserialize)]
struct SpineNode {
    id: String,
    #[serde(default)]
    kind: String,
    pos: [f32; 3],
    #[serde(default)]
    level: String,
}

#[derive(Deserialize)]
struct SpineEdge {
    id: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    from_node: String,
    #[serde(default)]
    to_node: String,
    #[serde(default)]
    surface: String,
    #[serde(default)]
    controls_x_y_z_m: Vec<[f32; 3]>,
    #[serde(default)]
    traversal_mask: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> WalkGraph {
        WalkGraph::from_plan_spines()
    }

    /// W2: the shared walk graph exposes explicit upper-deck doors on the P1
    /// arcade, not a bare landing with no way in.
    #[test]
    fn w2_walk_graph_exposes_upper_deck_doors() {
        let graph = graph();
        let doors = graph.doors();
        assert!(
            doors.len() >= 2,
            "the arcade needs a door at each end, found {}",
            doors.len()
        );
        let arcade_doors: Vec<&WalkDoor> = doors
            .iter()
            .filter(|door| door.level == WalkLevel::Arcade)
            .collect();
        assert!(
            arcade_doors.len() >= 2,
            "two upper-deck doors expected, found {}",
            arcade_doors.len()
        );
        for door in arcade_doors {
            let node = graph.node(door.node).expect("door node");
            assert_eq!(node.level, WalkLevel::Arcade);
            assert!(
                door.pos.distance(node.pos) < 1e-6,
                "door {} is not on its landing",
                door.id
            );
        }
        // The P1 arcade itself is the upper deck the doors serve.
        let p1 = graph
            .node_by_key("hk026:node:P1@start")
            .expect("P1 start landing");
        assert_eq!(graph.node(p1).expect("node").level, WalkLevel::Arcade);
    }

    /// W2: a pedestrian can climb from the ground to the arcade, cross it, drop
    /// back to the east ground landing and return to the west landing. Every leg
    /// must exist or the loop is a one-way trap.
    #[test]
    fn w2_pedestrian_loop_round_trips() {
        let graph = graph();
        let west_ground = "hk026:node:p1_stair_west@start";
        let arcade_east = "hk026:node:P1@end";
        let east_ground = "hk026:node:p1_stair_east@end";
        let up = graph
            .route_keys(west_ground, arcade_east)
            .expect("climb to arcade");
        let down = graph
            .route_keys(arcade_east, east_ground)
            .expect("drop to east ground");
        let back = graph
            .route_keys(east_ground, west_ground)
            .expect("return to west ground");
        assert!(up.len() >= 3, "climb path {up:?}");
        assert!(
            up.iter()
                .any(|node| graph.node(*node).expect("node").level == WalkLevel::Arcade),
            "the climb must visit the upper deck"
        );
        assert_eq!(up.first().copied(), graph.node_by_key(west_ground));
        assert_eq!(up.last().copied(), graph.node_by_key(arcade_east));
        assert_eq!(down.first().copied(), graph.node_by_key(arcade_east));
        assert_eq!(down.last().copied(), graph.node_by_key(east_ground));
        assert_eq!(back.first().copied(), graph.node_by_key(east_ground));
        assert_eq!(back.last().copied(), graph.node_by_key(west_ground));
        // The return loop itself is the adapter-authored ground link, so the
        // circuit does not need an invented cross-level shortcut.
        assert!(
            graph
                .edges()
                .iter()
                .any(|edge| edge.adapter && edge.id == format!("{P1_GROUND_RETURN_ID}@west")),
            "the P1 ground return loop is missing"
        );
    }

    /// W2: every level-changing walk edge is an authored stair or ramp. A walk
    /// ribbon may never teleport between decks.
    #[test]
    fn w2_walk_graph_changes_level_only_on_stairs_or_ramps() {
        let graph = graph();
        for edge in graph.edges() {
            let from = graph.node(edge.from).expect("from");
            let to = graph.node(edge.to).expect("to");
            if from.level != to.level {
                assert!(
                    edge.traversal.changes_level(),
                    "{} changes {} -> {} without a stair/ramp",
                    edge.id,
                    from.level.label(),
                    to.level.label()
                );
            }
        }
    }

    /// W2: the real P1 arcade run is sampled, not an endpoint chord. Its
    /// authored length is 166.27 m; the chord is much shorter.
    #[test]
    fn w2_walk_run_uses_the_authored_polyline() {
        let graph = graph();
        let edge = graph
            .edges()
            .iter()
            .find(|edge| edge.id == "hk026:edge:P1")
            .expect("P1 arcade edge");
        assert!(
            (edge.run.length() - 166.2678).abs() < 0.5,
            "P1 run length {:.3} m is not the authored arc",
            edge.run.length()
        );
        let chord = edge.run.start().distance(edge.run.end());
        assert!(
            edge.run.length() > chord + 5.0,
            "P1 arcade collapsed to its {} m chord",
            chord
        );
        let mid = edge.run.sample_at(edge.run.length() * 0.5).pos;
        assert!(
            mid.distance(edge.run.start().lerp(edge.run.end(), 0.5)) > 1.0,
            "mid-run pose {mid:?} is still on the chord"
        );
    }
}
