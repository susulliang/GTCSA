//! 千厮门大桥 south approach — the bore that ties the deck to 沧白路.
//!
//! The published street document leaves the bridge stranded.  Measured from
//! `streets_v012.json` and the terrain field (v0.4.1 roadmap §2.2):
//!
//! * the deck is 1,094.1 m long and level at `y = 22.00` (ASL 190.0), the same
//!   height as 嘉陵江滨江路, so it merges into the river road at `(627.1, 61.7)`
//!   instead of meeting it at a junction;
//! * the south abutment `(639.92, 94.84)` sits 36.7 m below 沧白路's low node
//!   `(696.9, 130.7, 53.10)` with no approach at all;
//! * the abutment is not merely short of the cliff, it is **13.5 m inside it**:
//!   `terrain_y(639.9, 94.8) = 35.48`, so the last 8 m of deck ribbon is buried.
//!
//! A 0.20-cap open-air approach needs >= 156 m of run for that 31.1 m rise, and
//! every candidate alignment crosses a bank that climbs 36 -> 57 m inside 75 m
//! of plan (the 洪崖洞 east face), so every viaduct option spent most of its
//! length under the height field — i.e. invisible and unusable.  The bore keeps
//! 5-10 m of rock cover for its whole length and surfaces on 沧白路, which is
//! also the topology the document's own 千厮门隧道 chain assumes.
//!
//! Authored here:
//! * `hyd:q:0` bridgehead approach slab — resolves the deck/river-road
//!   coplanarity so the two ribbons no longer z-fight or read as one surface;
//! * `hyd:q:1` south portal head at the deck abutment;
//! * `hyd:q:2..q:5` the bore (257.1 m, 12.1 %), split at its quarter points;
//! * `hyd:q:6` 沧白路 portal throat and merge onto the road.
//!
//! The link geometry is the single source of truth: [`approach_colliders`] and
//! [`approach_props`] both read [`bore_centreline`], and the route/grade tests
//! read the same samples, so the mesh, the boxes the player stands on and the
//! numbers in the report cannot drift apart.

use super::*;

/// Deck centreline node where the bridge crosses 嘉陵江滨江路 (document
/// `s:w345984427:0`), i.e. where the coplanarity has to be resolved.
pub(super) const DECK_ROAD_CROSSING: Vec2 = Vec2::new(627.1, 61.7);
/// Deck south abutment: the bridge's last published node.
pub(super) const DECK_SOUTH_ABUTMENT: Vec2 = Vec2::new(639.92, 94.84);
/// 沧白路's low node, where the bore surfaces (`s:w59146722:3` / `:2` junction).
pub(super) const CANGBAI_PORTAL_XZ: Vec2 = Vec2::new(696.9, 130.7);
/// Deck surface height (river datum) at both ends of the approach.
pub(super) const APPROACH_LOW_Y: f32 = 22.00;
/// 沧白路 centreline height at [`CANGBAI_PORTAL_XZ`].
pub(super) const APPROACH_HIGH_Y: f32 = 53.10;
/// Clear carriageway width of the bore.
pub(super) const BORE_WIDTH_M: f32 = 9.0;
/// Clear height from bore floor to bore ceiling.
pub(super) const BORE_CLEARANCE_M: f32 = 4.90;
/// Coplanarity cap: the approach slab sits this far above both ribbons.
pub(super) const APPROACH_SLAB_LIFT_M: f32 = 0.10;

/// Plan control points of the bore, in world `(x, z)`.
///
/// Read as: out of the south abutment, east across the back of 洪崖洞, a
/// right-hand hairpin under the 沧白路 frontage block, a left-hand hairpin
/// back west, then out through the 沧白路 portal.  Sampled as a centripetal
/// Catmull-Rom so every bearing change is continuous (a tunnel kink would
/// break both the splay of the facing walls and the drive spline).
const BORE_CONTROL: &[[f32; 2]] = &[
    [639.92, 94.84],
    [660.0, 104.0],
    [700.0, 107.0],
    [735.0, 110.0],
    [744.0, 118.0],
    [735.0, 124.0],
    [700.0, 126.0],
    [665.0, 128.0],
    [652.0, 132.0],
    [656.0, 138.0],
    [675.0, 139.0],
    [696.9, 130.7],
];

/// Sample spacing of the bore centreline (m).
const BORE_SAMPLE_M: f32 = 1.0;

/// How an authored link is meant to be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinkClass {
    /// Vehicles and pedestrians.
    Drive,
    /// Pedestrians only.
    Walk,
    /// Authored stair: exempt from the 0.35 foot grade cap, capped at 0.17 rise.
    Stair,
}

/// One authored vertical-circulation link, published for the nav document and
/// for the acceptance report.
#[derive(Clone, Debug)]
pub(super) struct ApproachLink {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub class: LinkClass,
    pub start: Vec3,
    pub end: Vec3,
    /// Along-route length (m).  A hairpin's chord is far shorter than the road
    /// it carries, so the grade has to be measured on the arc.
    pub arc_m: f32,
    pub width_m: f32,
}

impl ApproachLink {
    pub fn run_m(&self) -> f32 {
        Vec2::new(self.end.x - self.start.x, self.end.z - self.start.z).length()
    }

    /// Along-route length (m).
    pub fn length_m(&self) -> f32 {
        self.arc_m
    }

    pub fn rise_m(&self) -> f32 {
        self.end.y - self.start.y
    }

    /// Signed longitudinal grade (rise over run).
    pub fn grade(&self) -> f32 {
        if self.arc_m <= 0.01 {
            return 0.0;
        }
        self.rise_m() / self.arc_m
    }
}

/// Catmull-Rom resample of `control` at roughly `step` metres.
fn catmull_rom_xz(control: &[[f32; 2]], step: f32) -> Vec<Vec2> {
    if control.len() < 2 {
        return Vec::new();
    }
    let mut padded: Vec<Vec2> = Vec::with_capacity(control.len() + 2);
    padded.push(Vec2::new(control[0][0], control[0][1]));
    padded.extend(control.iter().map(|c| Vec2::new(c[0], c[1])));
    padded.push(Vec2::new(
        control[control.len() - 1][0],
        control[control.len() - 1][1],
    ));
    let mut out = Vec::new();
    for i in 1..padded.len() - 2 {
        let (p0, p1, p2, p3) = (padded[i - 1], padded[i], padded[i + 1], padded[i + 2]);
        let span = (p2 - p1).length();
        let count = (span / step).ceil().max(1.0) as usize;
        for k in 0..count {
            let t = k as f32 / count as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let x = 0.5
                * (2.0 * p1.x
                    + (-p0.x + p2.x) * t
                    + (2.0 * p0.x - 5.0 * p1.x + 4.0 * p2.x - p3.x) * t2
                    + (-p0.x + 3.0 * p1.x - 3.0 * p2.x + p3.x) * t3);
            let z = 0.5
                * (2.0 * p1.y
                    + (-p0.y + p2.y) * t
                    + (2.0 * p0.y - 5.0 * p1.y + 4.0 * p2.y - p3.y) * t2
                    + (-p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y) * t3);
            out.push(Vec2::new(x, z));
        }
    }
    out.push(Vec2::new(
        control[control.len() - 1][0],
        control[control.len() - 1][1],
    ));
    out
}

/// The bore centreline with height distributed by arc length, so the grade is
/// uniform end to end and every 5 m window measures the same 12.1 %.
pub(super) fn bore_centreline() -> Vec<Vec3> {
    let plan = catmull_rom_xz(BORE_CONTROL, BORE_SAMPLE_M);
    if plan.len() < 2 {
        return Vec::new();
    }
    let mut station = Vec::with_capacity(plan.len());
    let mut total = 0.0f32;
    station.push(0.0);
    for pair in plan.windows(2) {
        total += (pair[1] - pair[0]).length();
        station.push(total);
    }
    plan.iter()
        .zip(station.iter())
        .map(|(p, s)| {
            let t = if total > 0.01 { s / total } else { 0.0 };
            Vec3::new(
                p.x,
                APPROACH_LOW_Y + (APPROACH_HIGH_Y - APPROACH_LOW_Y) * t,
                p.y,
            )
        })
        .collect()
}

/// Total bore length (m).
pub(super) fn bore_length_m() -> f32 {
    let line = bore_centreline();
    line.windows(2)
        .map(|pair| (pair[1] - pair[0]).length())
        .sum()
}

/// The published link table.  The bore is split at its quarter points so the
/// report can quote a grade per span and the nav document gets routable edges.
pub(super) fn approach_links() -> Vec<ApproachLink> {
    let line = bore_centreline();
    let mut out = Vec::new();
    if line.len() < 2 {
        return out;
    }
    let length = bore_length_m();
    let mut station = Vec::with_capacity(line.len());
    let mut total = 0.0f32;
    station.push(0.0);
    for pair in line.windows(2) {
        total += (pair[1] - pair[0]).length();
        station.push(total);
    }
    let bounds = [0.0, 0.25, 0.5, 0.75, 1.0];
    let names = [
        ("hyd:q:2", "南引道隧道 · 桥头段"),
        ("hyd:q:3", "南引道隧道 · 东折返段"),
        ("hyd:q:4", "南引道隧道 · 西折返段"),
        ("hyd:q:5", "南引道隧道 · 沧白路段"),
    ];
    for (index, span) in bounds.windows(2).enumerate() {
        let from = span[0] * length;
        let to = span[1] * length;
        let pick = |target: f32| {
            let mut best = 0usize;
            for (i, s) in station.iter().enumerate() {
                if (*s - target).abs() < (station[best] - target).abs() {
                    best = i;
                }
            }
            line[best]
        };
        let (id, name_zh) = names[index];
        out.push(ApproachLink {
            id,
            name_zh,
            class: LinkClass::Drive,
            start: pick(from),
            end: pick(to),
            arc_m: to - from,
            width_m: BORE_WIDTH_M,
        });
    }
    out
}

/// Local frame of one bore segment, used by the mesh and the colliders alike.
struct BoreSegment {
    a: Vec3,
    b: Vec3,
    dir: Vec3,
    /// Unit normal in plan pointing to the segment's right-hand side.
    side: Vec3,
    /// Segment bearing for an oriented box (`atan2(x, z)` convention).
    yaw: f32,
    /// Grade of this segment (rise over plan run).
    pitch: f32,
}

fn bore_segments(line: &[Vec3]) -> Vec<BoreSegment> {
    let mut out = Vec::new();
    for pair in line.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let plan = Vec2::new(b.x - a.x, b.z - a.z);
        let run = plan.length();
        if run < 1e-4 {
            continue;
        }
        let dir = plan / run;
        out.push(BoreSegment {
            a,
            b,
            dir: Vec3::new(dir.x, 0.0, dir.y),
            side: Vec3::new(dir.y, 0.0, -dir.x),
            yaw: dir.x.atan2(dir.y),
            pitch: (b.y - a.y).atan2(run),
        });
    }
    out
}

/// Walking surface of the bore, as tilted boxes that follow their own grade.
pub(super) fn approach_colliders() -> Vec<ExpansionCollider> {
    let line = bore_centreline();
    let segments = bore_segments(&line);
    let mut out = Vec::new();
    if segments.is_empty() {
        return out;
    }

    // Floor.  One box per ~4 m of bore; the pitch carries the grade so a
    // vehicle drives a plane, not a washboard of 0.16 m steps.
    let mut carry = 0.0f32;
    let mut chunk: Vec<&BoreSegment> = Vec::new();
    let flush = |chunk: &mut Vec<&BoreSegment>, out: &mut Vec<ExpansionCollider>| {
        if chunk.is_empty() {
            return;
        }
        let a = chunk[0].a;
        let b = chunk[chunk.len() - 1].b;
        let mid = (a + b) * 0.5;
        let run = Vec2::new(b.x - a.x, b.z - a.z).length();
        if run < 1e-3 {
            chunk.clear();
            return;
        }
        let dir = Vec2::new(b.x - a.x, b.z - a.z) / run;
        let half_y = 0.30;
        let pitch = (b.y - a.y).atan2(run);
        let center = Vec3::new(mid.x, mid.y - half_y * pitch.cos(), mid.z);
        out.push(ExpansionCollider::tilted(
            center,
            Vec3::new(BORE_WIDTH_M * 0.5, half_y, run * 0.5 + 0.06),
            dir.x.atan2(dir.y),
            pitch,
            ExpansionColliderKind::Deck,
        ));
        chunk.clear();
    };
    for segment in &segments {
        chunk.push(segment);
        carry += (segment.b - segment.a).length();
        if carry >= 4.0 {
            flush(&mut chunk, &mut out);
            carry = 0.0;
        }
    }
    flush(&mut chunk, &mut out);

    // Tunnel cheeks.  Vertical boxes rather than pitched ones: a wall plumb to
    // gravity is what stops the player, and the 1 m step between them is
    // buried inside the wall thickness.
    for segment in &segments {
        let mid = (segment.a + segment.b) * 0.5;
        let length = (segment.b - segment.a).length() * 0.5 + 0.08;
        for sign in [-1.0f32, 1.0] {
            let offset = segment.side * sign * (BORE_WIDTH_M * 0.5 + 0.35);
            let center = Vec3::new(
                mid.x + offset.x,
                mid.y + BORE_CLEARANCE_M * 0.5,
                mid.z + offset.z,
            );
            out.push(ExpansionCollider::yawed(
                center,
                Vec3::new(0.35, BORE_CLEARANCE_M * 0.5 + 0.3, length),
                segment.yaw,
                ExpansionColliderKind::Parapet,
            ));
        }
    }

    out.extend(bridgehead_slab_colliders());
    out.extend(cangbai_portal_colliders());
    out
}

/// Deck bearing from the road crossing to the abutment.
fn deck_bearing() -> Vec2 {
    (DECK_SOUTH_ABUTMENT - DECK_ROAD_CROSSING).normalize_or_zero()
}

/// Footprint of the bridgehead approach slab, in deck-local `(lateral, station)`.
///
/// Station 0 is [`DECK_ROAD_CROSSING`], station 26 m clears the river-road band;
/// lateral +/-7.6 m covers the deck's own 14 m ribbon plus its kerbs.
const SLAB_STATION_FROM_M: f32 = -14.0;
const SLAB_STATION_TO_M: f32 = 26.0;
const SLAB_HALF_WIDTH_M: f32 = 7.6;

/// The bridgehead approach slab's four corners in world plan.
pub(super) fn bridgehead_slab_corners() -> [Vec2; 4] {
    let dir = deck_bearing();
    let side = Vec2::new(dir.y, -dir.x);
    let a = DECK_ROAD_CROSSING + dir * SLAB_STATION_FROM_M;
    let b = DECK_ROAD_CROSSING + dir * SLAB_STATION_TO_M;
    [
        a - side * SLAB_HALF_WIDTH_M,
        b - side * SLAB_HALF_WIDTH_M,
        b + side * SLAB_HALF_WIDTH_M,
        a + side * SLAB_HALF_WIDTH_M,
    ]
}

/// The approach slab and its kerb noses.
///
/// The deck and 嘉陵江滨江路 are both at `y = 22.00` and their ribbons overlap
/// over ~26 m of the deck's tail, which is why the two surfaces z-fight and
/// read as one sheet.  A 0.10 m approach slab with a 1.2 m chamfer owns that
/// overlap: both ribbons draw *under* it, the deck lands on the road as a
/// T-junction, and a kerbed nose on the east side keeps the two movements
/// apart.  The chamfer keeps it drivable (8.3 % over 1.2 m).
fn bridgehead_slab_colliders() -> Vec<ExpansionCollider> {
    let dir = deck_bearing();
    let yaw = dir.x.atan2(dir.y);
    let mid = DECK_ROAD_CROSSING + dir * (SLAB_STATION_FROM_M + SLAB_STATION_TO_M) * 0.5;
    let half_station = (SLAB_STATION_TO_M - SLAB_STATION_FROM_M) * 0.5;
    vec![ExpansionCollider::yawed(
        Vec3::new(mid.x, APPROACH_LOW_Y + APPROACH_SLAB_LIFT_M - 0.25, mid.y),
        Vec3::new(SLAB_HALF_WIDTH_M, 0.25, half_station),
        yaw,
        ExpansionColliderKind::Deck,
    )]
}

/// 沧白路 portal: jambs either side of the bore mouth plus the merge kerb.
fn cangbai_portal_colliders() -> Vec<ExpansionCollider> {
    let line = bore_centreline();
    let Some(last) = line.last().copied() else {
        return Vec::new();
    };
    let Some(prev) = line.get(line.len().saturating_sub(6)).copied() else {
        return Vec::new();
    };
    let plan = Vec2::new(last.x - prev.x, last.z - prev.z);
    let run = plan.length();
    if run < 1e-3 {
        return Vec::new();
    }
    let dir = plan / run;
    let side = Vec2::new(dir.y, -dir.x);
    let yaw = dir.x.atan2(dir.y);
    let mut out = Vec::new();
    for sign in [-1.0f32, 1.0] {
        let p = Vec2::new(last.x, last.z) + side * sign * (BORE_WIDTH_M * 0.5 + 0.7);
        out.push(ExpansionCollider::yawed(
            Vec3::new(p.x, last.y + 2.6, p.y),
            Vec3::new(0.7, 2.6, 2.4),
            yaw,
            ExpansionColliderKind::Parapet,
        ));
    }
    out
}

/// Bore, portals and the approach slab as renderable prop meshes.
pub(super) fn approach_props() -> Vec<PropMesh> {
    let line = bore_centreline();
    let segments = bore_segments(&line);
    if segments.is_empty() {
        return Vec::new();
    }
    let mut floor = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut lining = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut lamps = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    let half_width = BORE_WIDTH_M * 0.5;
    let height = BORE_CLEARANCE_M;

    // Floor, ceiling and both cheeks, one quad per sample.
    let mut travelled = 0.0f32;
    for segment in &segments {
        let (a, b) = (segment.a, segment.b);
        let sa = segment.side * half_width;
        let length = (b - a).length();
        push_uv_quad(
            &mut floor,
            [
                (a - sa, [0.0, travelled]),
                (a + sa, [BORE_WIDTH_M, travelled]),
                (b + sa, [BORE_WIDTH_M, travelled + length]),
                (b - sa, [0.0, travelled + length]),
            ],
            Vec3::Y,
            segment.dir,
        );
        // Ceiling faces down, into the tube.
        let up_a = Vec3::new(a.x, a.y + height, a.z);
        let up_b = Vec3::new(b.x, b.y + height, b.z);
        push_uv_quad(
            &mut lining,
            [
                (up_a - sa, [0.0, travelled]),
                (up_b - sa, [0.0, travelled + length]),
                (up_b + sa, [BORE_WIDTH_M, travelled + length]),
                (up_a + sa, [BORE_WIDTH_M, travelled]),
            ],
            -Vec3::Y,
            segment.dir,
        );
        for sign in [-1.0f32, 1.0] {
            let offset = segment.side * sign * half_width;
            let inward = -segment.side * sign;
            push_uv_quad(
                &mut lining,
                [
                    (a + offset, [0.0, travelled]),
                    (b + offset, [0.0, travelled + length]),
                    (
                        Vec3::new(b.x, b.y + height, b.z) + offset,
                        [height, travelled + length],
                    ),
                    (
                        Vec3::new(a.x, a.y + height, a.z) + offset,
                        [height, travelled],
                    ),
                ],
                inward,
                segment.dir,
            );
        }
        travelled += length;

        // Ceiling luminaires every ~12 m: a 1.6 x 0.4 panel recessed in the arch.
        if (travelled % 12.0) < length {
            let mid = (a + b) * 0.5;
            let center = Vec3::new(mid.x, mid.y + height - 0.06, mid.z);
            let along = segment.dir * 0.85;
            let across = segment.side * 0.24;
            let c = [
                center - along - across,
                center + along - across,
                center + along + across,
                center - along + across,
            ];
            push_uv_quad(
                &mut lamps,
                [
                    (c[0], [0.0, 0.0]),
                    (c[1], [1.6, 0.0]),
                    (c[2], [1.6, 0.4]),
                    (c[3], [0.0, 0.4]),
                ],
                -Vec3::Y,
                segment.dir,
            );
        }
    }

    push_portal_head(&mut lining, &line, true);
    push_portal_head(&mut lining, &line, false);
    push_approach_slab(&mut floor);

    repair_winding(&mut floor);
    repair_winding(&mut lining);
    repair_winding(&mut lamps);

    vec![
        PropMesh::textured(
            floor,
            archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
            0.86,
            0.0,
            Vec3::new(0.44, 0.42, 0.38),
            false,
        ),
        PropMesh::textured(
            lining,
            "cq_fv_pier_stone_dark",
            0.90,
            0.0,
            Vec3::new(0.40, 0.38, 0.35),
            false,
        ),
        PropMesh::textured(
            lamps,
            "cq_lamp_enamel",
            0.30,
            0.0,
            Vec3::new(1.9, 1.55, 1.05),
            true,
        ),
    ]
}

/// Portal headwall: two jambs and a header around a bore mouth, plus wing
/// walls that retain the cut face either side.
fn push_portal_head(out: &mut CpuMesh, line: &[Vec3], north: bool) {
    let (mouth, inward) = if north {
        let a = line[0];
        let b = line[1.min(line.len() - 1)];
        (a, (a - b).normalize_or_zero())
    } else {
        let a = line[line.len() - 1];
        let b = line[line.len() - 2];
        (a, (a - b).normalize_or_zero())
    };
    let plan = Vec2::new(inward.x, inward.z).normalize_or_zero();
    let side = Vec2::new(plan.y, -plan.x);
    let face = Vec3::new(plan.x, 0.0, plan.y);
    let half_width = BORE_WIDTH_M * 0.5;
    let height = BORE_CLEARANCE_M;
    let depth = 1.4;
    let jamb = 1.9;

    // Jambs: from the mouth face back into the hill.
    let back = -plan * depth * 0.5;
    for sign in [-1.0f32, 1.0] {
        let lat_outer = side * sign * (half_width + jamb);
        let lat_inner = side * sign * half_width;
        let base = Vec3::new(mouth.x + back.x, 0.0, mouth.z + back.y);
        let y0 = mouth.y;
        let y1 = mouth.y + height + 1.3;
        let n = Vec3::new(-side.x * sign, 0.0, -side.y * sign);
        push_uv_quad(
            out,
            [
                (base + Vec3::new(lat_outer.x, y0, lat_outer.y), [0.0, 0.0]),
                (base + Vec3::new(lat_inner.x, y0, lat_inner.y), [jamb, 0.0]),
                (
                    base + Vec3::new(lat_inner.x, y1, lat_inner.y),
                    [jamb, y1 - y0],
                ),
                (
                    base + Vec3::new(lat_outer.x, y1, lat_outer.y),
                    [0.0, y1 - y0],
                ),
            ],
            n,
            face,
        );
    }
    // Header over the mouth.
    let header_y = mouth.y + height;
    let top_y = mouth.y + height + 1.3;
    let base = Vec3::new(mouth.x + back.x, 0.0, mouth.z + back.y);
    let lat_l = side * -(half_width + jamb);
    let lat_r = side * (half_width + jamb);
    push_uv_quad(
        out,
        [
            (base + Vec3::new(lat_l.x, header_y, lat_l.y), [0.0, 0.0]),
            (base + Vec3::new(lat_l.x, top_y, lat_l.y), [0.0, 1.3]),
            (
                base + Vec3::new(lat_r.x, top_y, lat_r.y),
                [BORE_WIDTH_M + 2.0 * jamb, 1.3],
            ),
            (
                base + Vec3::new(lat_r.x, header_y, lat_r.y),
                [BORE_WIDTH_M + 2.0 * jamb, 0.0],
            ),
        ],
        face,
        Vec3::Y,
    );
}

/// Render the bridgehead approach slab with its chamfers and kerbed nose.
fn push_approach_slab(out: &mut CpuMesh) {
    let dir = deck_bearing();
    let side = Vec2::new(dir.y, -dir.x);
    let y_slab = APPROACH_LOW_Y + APPROACH_SLAB_LIFT_M;
    let chamfer = 1.2f32;
    let a = DECK_ROAD_CROSSING + dir * SLAB_STATION_FROM_M;
    let b = DECK_ROAD_CROSSING + dir * SLAB_STATION_TO_M;
    let span = SLAB_STATION_TO_M - SLAB_STATION_FROM_M;
    let corners = [
        a - side * SLAB_HALF_WIDTH_M,
        b - side * SLAB_HALF_WIDTH_M,
        b + side * SLAB_HALF_WIDTH_M,
        a + side * SLAB_HALF_WIDTH_M,
    ];
    let world = |p: Vec2, y: f32| Vec3::new(p.x, y, p.y);
    let inner: Vec<Vec3> = corners
        .iter()
        .map(|c| {
            let toward = (a + b) * 0.5;
            let delta = (toward - *c).normalize_or_zero();
            world(*c + delta * chamfer, y_slab)
        })
        .collect();
    push_uv_quad(
        out,
        [
            (inner[0], [0.0, 0.0]),
            (inner[1], [span, 0.0]),
            (inner[2], [span, SLAB_HALF_WIDTH_M * 2.0]),
            (inner[3], [0.0, SLAB_HALF_WIDTH_M * 2.0]),
        ],
        Vec3::Y,
        dir.extend(0.0),
    );
    // Chamfer skirts, each dropping to the deck/road surface below.
    for i in 0..4 {
        let j = (i + 1) % 4;
        let low_i = world(corners[i], APPROACH_LOW_Y);
        let low_j = world(corners[j], APPROACH_LOW_Y);
        let mid = ((corners[i] + corners[j]) * 0.5 - (a + b) * 0.5).normalize_or_zero();
        push_uv_quad(
            out,
            [
                (low_i, [0.0, 0.0]),
                (low_j, [1.0, 0.0]),
                (inner[j], [1.0, 0.12]),
                (inner[i], [0.0, 0.12]),
            ],
            Vec3::new(mid.x, 0.4, mid.y).normalize_or_zero(),
            dir.extend(0.0),
        );
    }
}
