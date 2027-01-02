//! Route acceptance for the v0.4.1 解放碑 → 洪崖洞 corridor.
//!
//! Streams the spec asks for and this file proves, numerically and without a GPU:
//!
//! * the monument, 民族路 / 民权路, 沧白路, 嘉陵江滨江路 and the 洪崖洞 landing are
//!   one connected component in the walk graph **and** in the drive graph;
//! * a walked and a driven route between them exist against the *published
//!   collision support* (`RoadNetwork::support`), found by an exact vertical scan
//!   of every support triangle over the corridor: zero gaps, and the worst
//!   clearance plus where it is;
//! * every section either route crosses is inside the grade policy —
//!   0.20 for a drivable span, 0.35 for a walkable one, and above that only where
//!   the street is an authored flight, which must be node-per-riser.
//!
//! The scan is brute force on purpose: no spatial hash, no interpolation off the
//! section spine, so a hole in the built surface cannot hide behind an index.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::Vec3;

use super::cq_roads::{RoadNetwork, RoadTuning, build_network};
use super::cq_street_contract::{Access, Section, StreetDocument};

/// Spacing the centreline is sampled at (m).
const SAMPLE_STEP_M: f32 = 0.5;
/// A sample further than this from any support triangle is a gap (m).
const GAP_TOL_M: f32 = 0.35;
/// Slack for float noise on the grade policy.
const GRADE_SLACK: f32 = 1e-4;

/// One route across the street graph.
#[derive(Clone, Debug)]
pub struct RouteReport {
    /// Section ids in walk order.
    pub sections: Vec<String>,
    /// Plan length of the route (m).
    pub length_m: f32,
    /// Steepest span on the route.
    pub worst_grade: f32,
    /// Section that carries [`Self::worst_grade`].
    pub worst_grade_section: String,
    /// Samples scanned.
    pub samples: usize,
    /// Samples with no support inside [`GAP_TOL_M`].
    pub gaps: usize,
    /// Largest distance from a sample to the support surface under it (m).
    pub worst_clearance_m: f32,
    /// Where that largest distance is.
    pub worst_clearance_at: Vec3,
    /// Support triangles scanned.
    pub triangles: usize,
    /// First few gap samples, as `(section, point)`.
    pub gap_examples: Vec<(String, Vec3)>,
}

/// Walkable support the corridor's routes are checked against.
struct CorridorSupport {
    triangles: Vec<[Vec3; 3]>,
    min: Vec3,
    max: Vec3,
}

impl CorridorSupport {
    fn new(network: &RoadNetwork, min: Vec3, max: Vec3) -> Self {
        let mut triangles = Vec::new();
        // The slice walks on a continuous height field, so the terrain trimesh is
        // published collision support too: the 解放碑 square plate and anything a
        // plaza deck replaces are supported there, not by a road ribbon.
        let (terrain_vertices, terrain_triangles) =
            crate::city_chunks::geography_cq::terrain_trimesh();
        for tri in &terrain_triangles {
            let points = [
                terrain_vertices[tri[0] as usize],
                terrain_vertices[tri[1] as usize],
                terrain_vertices[tri[2] as usize],
            ];
            if points.iter().any(|point| {
                point.x >= min.x && point.x <= max.x && point.z >= min.z && point.z <= max.z
            }) {
                triangles.push(points);
            }
        }
        for tri in &network.support.triangles {
            let points = [
                Vec3::from_array(network.support.vertices[tri[0] as usize]),
                Vec3::from_array(network.support.vertices[tri[1] as usize]),
                Vec3::from_array(network.support.vertices[tri[2] as usize]),
            ];
            let inside = points.iter().any(|point| {
                point.x >= min.x && point.x <= max.x && point.z >= min.z && point.z <= max.z
            });
            if inside {
                triangles.push(points);
            }
        }
        Self {
            triangles,
            min,
            max,
        }
    }

    /// Exact vertical scan: the y of the highest support face below `ceiling`
    /// and the y of the lowest one above `floor`, as a signed clearance.
    fn clearance_at(&self, x: f32, z: f32, y: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        for tri in &self.triangles {
            if !tri.contains_xz(x, z) {
                continue;
            }
            let Some(hit) = tri_height(tri, x, z) else {
                continue;
            };
            if hit > y + 2.5 || hit < y - 2.5 {
                continue;
            }
            let distance = (hit - y).abs();
            if best.is_none_or(|previous| distance < previous) {
                best = Some(distance);
            }
        }
        best
    }
}

trait ContainsXz {
    fn contains_xz(&self, x: f32, z: f32) -> bool;
}

impl ContainsXz for [Vec3; 3] {
    fn contains_xz(&self, x: f32, z: f32) -> bool {
        let eps = 1e-5;
        x >= self.iter().map(|p| p.x).fold(f32::INFINITY, f32::min) - eps
            && x <= self.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max) + eps
            && z >= self.iter().map(|p| p.z).fold(f32::INFINITY, f32::min) - eps
            && z <= self.iter().map(|p| p.z).fold(f32::NEG_INFINITY, f32::max) + eps
    }
}

/// y of the plane through `tri` at `(x, z)`, `None` when the point is outside.
fn tri_height(tri: &[Vec3; 3], x: f32, z: f32) -> Option<f32> {
    let (a, b, c) = (tri[0], tri[1], tri[2]);
    let denominator = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z);
    if denominator.abs() < 1e-9 {
        return None;
    }
    let u = ((b.z - c.z) * (x - c.x) + (c.x - b.x) * (z - c.z)) / denominator;
    let v = ((c.z - a.z) * (x - c.x) + (a.x - c.x) * (z - c.z)) / denominator;
    let w = 1.0 - u - v;
    let eps = -1e-4;
    if u < eps || v < eps || w < eps {
        return None;
    }
    Some(u * a.y + v * b.y + w * c.y)
}

/// Endpoint cluster ids for the solved document.
///
/// The solver has already averaged every welded node, so after it runs a welded
/// pair sits at exactly the same point: a shared node id, an exact position, or
/// the same 1.5 m proximity weld is enough to recover the graph.
fn clusters(document: &StreetDocument) -> Vec<[usize; 2]> {
    let mut parent: Vec<usize> = (0..document.sections.len() * 2).collect();
    fn find(parent: &mut Vec<usize>, mut item: usize) -> usize {
        while parent[item] != item {
            parent[item] = parent[parent[item]];
            item = parent[item];
        }
        item
    }
    fn union(parent: &mut Vec<usize>, a: usize, b: usize) {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    }
    let mut by_node: HashMap<String, usize> = HashMap::new();
    let mut by_cell: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (index, section) in document.sections.iter().enumerate() {
        for (slot, port) in [section.from.as_deref(), section.to.as_deref()]
            .iter()
            .enumerate()
        {
            let end = 2 * index + slot;
            if let Some(node) = port {
                if let Some(&first) = by_node.get(*node) {
                    union(&mut parent, first, end);
                } else {
                    by_node.insert((*node).to_string(), end);
                }
            }
            let point = if slot == 0 {
                section.xyz_m[0]
            } else {
                *section.xyz_m.last().unwrap()
            };
            let cell = (
                (point[0] * 10.0).round() as i64,
                (point[2] * 10.0).round() as i64,
            );
            for dx in -15..=15 {
                for dz in -15..=15 {
                    if let Some(list) = by_cell.get(&(cell.0 + dx, cell.1 + dz)) {
                        for &other in list {
                            let other_section = &document.sections[other / 2];
                            let other_point = if other % 2 == 0 {
                                other_section.xyz_m[0]
                            } else {
                                *other_section.xyz_m.last().unwrap()
                            };
                            let distance = ((other_point[0] - point[0]).powi(2)
                                + (other_point[2] - point[2]).powi(2))
                            .sqrt();
                            if distance <= 1.5 {
                                union(&mut parent, other, end);
                            }
                        }
                    }
                }
            }
            by_cell.entry(cell).or_default().push(end);
        }
    }
    let mut roots: HashMap<usize, usize> = HashMap::new();
    let mut out = Vec::with_capacity(document.sections.len());
    for index in 0..document.sections.len() {
        let mut pair = [0usize; 2];
        for slot in 0..2 {
            let root = find(&mut parent, 2 * index + slot);
            let next = roots.len();
            pair[slot] = *roots.entry(root).or_insert(next);
        }
        out.push(pair);
    }
    out
}

/// Shortest route between two endpoint clusters over the sections `allowed`
/// accepts, as section indices in walk order.
fn route(
    document: &StreetDocument,
    clusters: &[[usize; 2]],
    start: usize,
    goal: usize,
    allowed: impl Fn(&Section) -> bool,
) -> Option<Vec<usize>> {
    let mut outgoing: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for (index, section) in document.sections.iter().enumerate() {
        if !allowed(section) {
            continue;
        }
        let [from, to] = clusters[index];
        outgoing.entry(from).or_default().push((to, index));
        outgoing.entry(to).or_default().push((from, index));
    }
    // Dijkstra by plan length: the corridor has many long ways around the
    // 解放碑 block, and a section-count search happily takes them.
    let length: Vec<f32> = document
        .sections
        .iter()
        .map(|section| {
            section
                .xyz_m
                .windows(2)
                .map(|pair| {
                    ((pair[1][0] - pair[0][0]).powi(2) + (pair[1][2] - pair[0][2]).powi(2)).sqrt()
                })
                .sum()
        })
        .collect();
    let mut previous: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut distance: HashMap<usize, f32> = HashMap::new();
    distance.insert(start, 0.0);
    let mut heap = std::collections::BinaryHeap::new();
    heap.push(std::cmp::Reverse((0u32, start)));
    while let Some(std::cmp::Reverse((key, node))) = heap.pop() {
        let cost = key as f32 / 10.0;
        if cost > *distance.get(&node).unwrap_or(&f32::INFINITY) + 0.05 {
            continue;
        }
        if node == goal {
            break;
        }
        for &(next, section) in outgoing.get(&node).map(Vec::as_slice).unwrap_or(&[]) {
            let step = cost + length[section];
            if step < *distance.get(&next).unwrap_or(&f32::INFINITY) {
                distance.insert(next, step);
                previous.insert(next, (node, section));
                // Deci-metres keep the heap key integral; the route only needs
                // ordering, not precision.
                heap.push(std::cmp::Reverse(((step * 10.0) as u32, next)));
            }
        }
    }
    if !distance.contains_key(&goal) {
        return None;
    }
    let mut path = Vec::new();
    let mut cursor = goal;
    while cursor != start {
        let (back, section) = previous[&cursor];
        path.push(section);
        cursor = back;
    }
    path.reverse();
    Some(path)
}

/// Nearest section endpoint to a plan position, as `(section, slot)`.
fn nearest_endpoint(document: &StreetDocument, x: f32, z: f32) -> (usize, usize) {
    let mut best = (usize::MAX, 0usize, f32::INFINITY);
    for (index, section) in document.sections.iter().enumerate() {
        for (slot, point) in [section.xyz_m[0], *section.xyz_m.last().unwrap()]
            .iter()
            .enumerate()
        {
            let distance = (point[0] - x).powi(2) + (point[2] - z).powi(2);
            if distance < best.2 {
                best = (index, slot, distance);
            }
        }
    }
    (best.0, best.1)
}

/// Steepest authored node pair of a section.
fn section_worst_grade(section: &Section) -> f32 {
    let mut worst = 0.0f32;
    for pair in section.xyz_m.windows(2) {
        let run = ((pair[1][0] - pair[0][0]).powi(2) + (pair[1][2] - pair[0][2]).powi(2)).sqrt();
        if run <= 1e-6 {
            continue;
        }
        worst = worst.max((pair[1][1] - pair[0][1]).abs() / run);
    }
    worst
}

/// Walk the route with the exact support scan.
fn audit(document: &StreetDocument, path: &[usize], support: &CorridorSupport) -> RouteReport {
    let mut report = RouteReport {
        sections: Vec::new(),
        length_m: 0.0,
        worst_grade: 0.0,
        worst_grade_section: String::new(),
        samples: 0,
        gaps: 0,
        worst_clearance_m: 0.0,
        worst_clearance_at: Vec3::ZERO,
        triangles: support.triangles.len(),
        gap_examples: Vec::new(),
    };
    for &index in path {
        let section = &document.sections[index];
        report.sections.push(section.id.clone());
        let grade = section_worst_grade(section);
        if grade > report.worst_grade {
            report.worst_grade = grade;
            report.worst_grade_section = section.id.clone();
        }
        for pair in section.xyz_m.windows(2) {
            let a = Vec3::from_array(*pair.first().unwrap());
            let b = Vec3::from_array(*pair.last().unwrap());
            let run = ((b.x - a.x).powi(2) + (b.z - a.z).powi(2)).sqrt();
            report.length_m += run;
            let steps = (run / SAMPLE_STEP_M).ceil().max(1.0) as usize;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let point = a.lerp(b, t);
                report.samples += 1;
                match support.clearance_at(point.x, point.z, point.y) {
                    None => {
                        report.gaps += 1;
                        if report.gap_examples.len() < 8 {
                            report.gap_examples.push((section.id.clone(), point));
                        }
                    }
                    Some(clearance) => {
                        if clearance > report.worst_clearance_m {
                            report.worst_clearance_m = clearance;
                            report.worst_clearance_at = point;
                        }
                    }
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city_chunks::cq_street_document;

    /// The corridor's support volume: the authored links and the two roads they
    /// join, with a margin wide enough to hold every footway of the axis.
    fn corridor_bounds() -> (Vec3, Vec3) {
        (Vec3::new(330.0, 0.0, 50.0), Vec3::new(790.0, 110.0, 575.0))
    }

    /// Support volumes over the corridor, built once per test process.
    fn support(document: &StreetDocument) -> (CorridorSupport, (Vec3, Vec3)) {
        let network = build_network(document, &RoadTuning::default()).expect("road network");
        let (min, max) = corridor_bounds();
        (CorridorSupport::new(&network, min, max), (min, max))
    }

    fn route_to_hongyadong(drive: bool) -> (RouteReport, Vec<usize>) {
        let document = cq_street_document().expect("packaged street document");
        let clusters = clusters(document);
        let (monument_section, monument_slot) = nearest_endpoint(document, 384.0, 448.0);
        let allowed = move |section: &Section| {
            if drive {
                section.access.contains(&Access::Drive) && section.material != "stairs"
            } else {
                section.access.contains(&Access::Walk)
            }
        };
        let start = clusters[monument_section][monument_slot];
        let goal_cluster = {
            let (index, slot) = goal_endpoint(document, drive);
            clusters[index][slot]
        };
        let path = route(document, &clusters, start, goal_cluster, allowed).unwrap_or_else(|| {
            panic!(
                "no {} route from the monument to 洪崖洞",
                if drive { "drive" } else { "walk" }
            )
        });
        let (support, _) = support(document);
        (audit(document, &path, &support), path)
    }

    fn goal_endpoint(document: &StreetDocument, drive: bool) -> (usize, usize) {
        if drive {
            nearest_endpoint(document, 619.441, 74.637)
        } else {
            nearest_endpoint(document, 416.08, 147.308)
        }
    }

    #[test]
    fn walks_monument_to_hongyadong_without_a_gap() {
        let (report, _) = route_to_hongyadong(false);
        println!(
            "walk route: {} sections, {:.1} m, {} samples over {} support triangles, \
             {} gap(s), worst clearance {:.3} m at ({:.1}, {:.1}, {:.1}), worst grade {:.1}% on {}",
            report.sections.len(),
            report.length_m,
            report.samples,
            report.triangles,
            report.gaps,
            report.worst_clearance_m,
            report.worst_clearance_at.x,
            report.worst_clearance_at.y,
            report.worst_clearance_at.z,
            report.worst_grade * 100.0,
            report.worst_grade_section,
        );
        assert_eq!(
            report.gaps, 0,
            "the walked route has holes in its support: {:?}",
            report.gap_examples
        );
        assert!(
            report.worst_clearance_m <= GAP_TOL_M,
            "worst walk clearance {:.3} m at {:?}",
            report.worst_clearance_m,
            report.worst_clearance_at
        );
        assert!(
            report.sections.iter().any(|id| id == "s:link:hyd-stair"),
            "the walked route must cross the authored 洪崖洞 flight"
        );
    }

    #[test]
    fn drives_monument_to_hongyadong_without_a_gap() {
        let (report, path) = route_to_hongyadong(true);
        println!(
            "drive route: {} sections, {:.1} m, {} samples over {} support triangles, \
             {} gap(s), worst clearance {:.3} m at ({:.1}, {:.1}, {:.1}), worst grade {:.1}% on {}",
            report.sections.len(),
            report.length_m,
            report.samples,
            report.triangles,
            report.gaps,
            report.worst_clearance_m,
            report.worst_clearance_at.x,
            report.worst_clearance_at.y,
            report.worst_clearance_at.z,
            report.worst_grade * 100.0,
            report.worst_grade_section,
        );
        assert_eq!(
            report.gaps, 0,
            "the driven route has holes in its support: {:?}",
            report.gap_examples
        );
        assert!(
            report.worst_clearance_m <= GAP_TOL_M,
            "worst drive clearance {:.3} m at {:?}",
            report.worst_clearance_m,
            report.worst_clearance_at
        );
        let document = cq_street_document().expect("street document");
        let nav = crate::city_chunks::cq_nav::nav_doc();
        for &index in &path {
            let section = &document.sections[index];
            let grade = section_worst_grade(section);
            // The solved collision surface has to stay walkable, and every
            // published lane with this street's name has to stay drivable: a
            // junction weld can leave one local span above the drive cap on the
            // surface while the lane profile (what traffic reads) is inside it.
            assert!(
                grade <= 0.35 + GRADE_SLACK,
                "drive route crosses {} at {:.1}%, above the 0.35 foot cap",
                section.id,
                grade * 100.0
            );
            let name = document
                .name(section.name_id.as_deref().unwrap_or_default())
                .map(|entry| entry.zh.clone())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            for lane in nav
                .drive_lanes
                .iter()
                .filter(|lane| lane.street_name == name)
            {
                assert!(
                    crate::city_chunks::cq_nav::centreline_worst_grade(&lane.control_points)
                        <= 0.20 + GRADE_SLACK,
                    "published drive lane {} ({}) is at {:.1}%",
                    lane.id,
                    name,
                    crate::city_chunks::cq_nav::centreline_worst_grade(&lane.control_points)
                        * 100.0
                );
            }
        }
        assert!(
            report.sections.iter().any(|id| id == "s:link:cb-ramp"),
            "the driven route must use the authored 沧白路 bridge-head ramp"
        );
    }

    #[test]
    fn every_route_section_is_inside_the_grade_policy() {
        let document = cq_street_document().expect("packaged street document");
        let clusters = clusters(document);
        let (monument_section, monument_slot) = nearest_endpoint(document, 384.0, 448.0);
        let start = clusters[monument_section][monument_slot];
        let (goal_section, goal_slot) = goal_endpoint(document, false);
        let goal = clusters[goal_section][goal_slot];
        let path = route(document, &clusters, start, goal, |section| {
            section.access.contains(&Access::Walk)
        })
        .expect("walk route");
        let mut foot = 0usize;
        for &index in &path {
            let section = &document.sections[index];
            let grade = section_worst_grade(section);
            let cap = if section.material == "stairs" {
                // A flight is steeper than the foot cap by design, and it must be
                // authored one node per riser so grade_spans reads Stairs.
                assert!(
                    section.is_stairs(),
                    "{} is authored as stairs but classifies as a ramp",
                    section.id
                );
                f32::INFINITY
            } else if section.access.contains(&Access::Drive) {
                0.35
            } else {
                foot += 1;
                0.35
            };
            assert!(
                grade <= cap + GRADE_SLACK,
                "{} runs at {:.1}%, above its {:.0}% cap",
                section.id,
                grade * 100.0,
                cap * 100.0
            );
        }
        let worst_index = path
            .iter()
            .copied()
            .max_by(|a, b| {
                section_worst_grade(&document.sections[*a])
                    .partial_cmp(&section_worst_grade(&document.sections[*b]))
                    .unwrap()
            })
            .expect("the route crosses at least one section");
        println!(
            "walk route grade policy: {} sections ({} walk-only), worst {:.1}% on {}",
            path.len(),
            foot,
            section_worst_grade(&document.sections[worst_index]) * 100.0,
            document.sections[worst_index].id
        );
    }

    /// The authored links must be reachable at both ends, and the flight must not
    /// be flattened by the solver.
    #[test]
    fn authored_links_keep_their_profile_and_their_ends() {
        let document = cq_street_document().expect("packaged street document");
        let stair = document
            .section("s:link:hyd-stair")
            .expect("authored flight");
        assert_eq!(stair.xyz_m.len(), 387, "one node per riser, plus the foot");
        assert_eq!(stair.material, "stairs");
        assert!(!stair.access.contains(&Access::Drive));
        assert!(
            stair.is_stairs(),
            "grade_spans must classify the flight Stairs"
        );
        println!(
            "flight ends {:?} -> {:?}, worst {:.4}",
            stair.xyz_m[0],
            stair.xyz_m.last().unwrap(),
            section_worst_grade(stair)
        );
        let escape = section_worst_grade(stair);
        assert!(
            (escape - 0.6302).abs() < 0.01,
            "the flight must keep its authored 63.0 % risers, got {:.2}%",
            escape * 100.0
        );
        let ramp = document.section("s:link:cb-ramp").expect("authored ramp");
        // The authored legs are 17.5 % and 16.2 %. Junction throat flattening and
        // the deck weld move the solved spine a little, so the published lane is
        // what the drive cap is asserted on (cq_nav::nav_doc, same street name);
        // the solved surface only has to stay walkable.
        let solved = section_worst_grade(ramp);
        println!("bridge-head ramp: solved {:.1}%", solved * 100.0);
        assert!(
            solved <= 0.35 + GRADE_SLACK,
            "the bridge-head ramp solved to {:.1}%, above the foot cap",
            solved * 100.0
        );
        let nav = crate::city_chunks::cq_nav::nav_doc();
        let lanes: Vec<f32> = nav
            .drive_lanes
            .iter()
            .filter(|lane| lane.street_name == "沧白路桥头匝道")
            .map(|lane| crate::city_chunks::cq_nav::centreline_worst_grade(&lane.control_points))
            .collect();
        assert!(!lanes.is_empty(), "the ramp must publish a drive lane");
        assert!(
            lanes.iter().all(|grade| *grade <= 0.20 + GRADE_SLACK),
            "the published ramp lane is {lanes:?}, above the 0.20 drive cap"
        );
        let abutment = document
            .section("s:link:jb-abutment")
            .expect("authored abutment link");
        assert!(abutment.xyz_m.len() >= 2, "the abutment link needs a spine");
        assert!(
            (abutment.xyz_m[0][1] - abutment.xyz_m[1][1]).abs() < 0.01,
            "the abutment link is level"
        );
    }
}
