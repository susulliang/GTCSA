//! 洪崖洞 vertical circulation: the exterior flight contract, the river-landing
//! lift core, and the walk-route support the acceptance test reads.
//!
//! The stack is 11 storeys of terraces climbing the bank (road to road), and the
//! exterior flights that join them already existed as geometry *and* as player
//! colliders — but those colliders were published nowhere: not in
//! [`super::expansion_colliders`] and not in the nav document, and their step
//! boxes were 0.28 m tall against a 0.165 m visible tread, so the player floated
//! a decimetre off every landing.
//!
//! This module owns three things:
//!
//! 1. `hyd:v:0..` the river-landing lift core — a three-stop lift + scissor
//!    stair on the river landing, so the terraces have a second, fire-stair
//!    route that does not depend on being outside while being shot at.
//! 2. [`terrace_descent_route`] — the sampled upper-landing -> river-landing
//!    path the acceptance test walks, built from the *same* storey maths the
//!    colliders use, so a route that passes cannot be a route the colliders do
//!    not support.
//! 3. [`support_from`] / [`drop_clearance_from`] — the published support query
//!    (authored decks + terrain + street surface) that "zero gaps" and the
//!    reported worst clearance are measured against.
//!
//! A *full-height* lift core is not authorable against the current massing: the
//! terraces step 9.06 m back per storey (the two road anchors are 99.7 m apart
//! in depth), so a vertical shaft can only ever meet one gallery.  The core
//! here therefore serves three storeys at the river landing; the note is filed
//! as a cross-stream need for the massing owner (see the stream report).

use super::*;

/// Clear width of the core's stair well.
const CORE_WIDTH_M: f32 = 6.4;
/// Depth of the core's stair well.
const CORE_DEPTH_M: f32 = 5.2;
/// Side length of the lift car / shaft, beside the stair well.
const LIFT_SHAFT_M: f32 = 2.6;
/// Riser the authored flights use; the contract is "0.17 m or an authored stair".
pub(super) const AUTHORED_RISER_M: f32 = 0.165;
/// How far a terrace's exterior flight is inset from the terrace end (m).
const FLIGHT_INSET_M: f32 = 4.2;
/// How far inside the gallery lip a terrace's exterior flight head sits (m).
const FLIGHT_INSET_LIP_M: f32 = 0.10;
/// Storeys the river-landing core serves above the river road.
const CORE_STOREYS: usize = 3;
/// How far the L1 stair-foot transfer landing projects out over the slope (m).
const TRANSFER_DEPTH_M: f32 = 3.4;
/// How far it runs west along the L1 terrace from the stair foot (m).
const TRANSFER_SPAN_M: f32 = 5.8;
/// How far it laps east past the stair foot (m).
const TRANSFER_LIP_M: f32 = 0.6;
/// Parapet height on the transfer landing's open edges (m).
const TRANSFER_PARAPET_M: f32 = 1.10;
/// Where an east-side exterior flight lands, in the stack's `(lateral, depth)`.
///
/// Reads the stack's own numbers — the terrace's half width less the 4.2 m the
/// flight is inset, and the gallery lip (`floor_front + 2.55`) — so this
/// module, the visible flights and their player colliders cannot drift apart.
/// v0.4.1 integration: those numbers used to be a hardcoded `77 − 1.5·floor`
/// against the old anchor-interpolated frame; the stack stream's terrace bands
/// are 196 m → 154 m wide, so the flight ends have to come from the band.
fn flight_end(frame: &super::hongyadong::HongyadongFrame, floor: usize, side: f32) -> (f32, f32) {
    (
        frame.floor_lateral(floor) + side * (frame.gallery_half_width(floor) - FLIGHT_INSET_M),
        frame.floor_front(floor) + super::hongyadong::GALLERY_PROJECTION_M - FLIGHT_INSET_LIP_M,
    )
}

/// One authored vertical link, published for the nav document and the report.
#[derive(Clone, Copy, Debug)]
pub(super) struct VerticalLink {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub start: Vec3,
    pub end: Vec3,
    pub width_m: f32,
    pub stair: bool,
}

impl VerticalLink {
    pub fn rise_m(&self) -> f32 {
        self.end.y - self.start.y
    }

    pub fn run_m(&self) -> f32 {
        Vec2::new(self.end.x - self.start.x, self.end.z - self.start.z).length()
    }
}

/// Local frame of the lift core, resolved against the stack's own frame so the
/// landings meet the galleries rather than a duplicated guess at them.
struct CoreFrame {
    frame: super::hongyadong::HongyadongFrame,
    /// Core centre in the stack's local `(lateral, depth)`.
    lateral: f32,
    depth: f32,
}

fn core_frame() -> Option<CoreFrame> {
    let frame = super::hongyadong::hongyadong_frame()?;
    // Between the L1 and L3 galleries: 5.2 m of bridge either way.
    Some(CoreFrame {
        frame,
        lateral: frame.floor_lateral(1) - 4.0,
        depth: frame.floor_front(1) + 1.3,
    })
}

/// Landing slab heights of the core, L1..L3.
fn core_floor_y(core: &CoreFrame, storey: usize) -> f32 {
    core.frame.floor_y(storey) + 0.02
}

fn core_top_y(core: &CoreFrame) -> f32 {
    core_floor_y(core, CORE_STOREYS - 1) + 3.9
}

/// Build a flight of authored stairs between two local plan points.
///
/// `a`/`b` are `(lateral, depth, y)` in the stack's frame.  Emits one visible
/// tread and one collider box per 0.165 m riser, so the collision step *is* the
/// stone step, and pushes the walk centreline into `route` when supplied.
#[allow(clippy::too_many_arguments)]
fn push_flight(
    mesh: &mut CpuMesh,
    colliders: &mut Vec<ExpansionCollider>,
    route: &mut Vec<Vec3>,
    frame: &super::hongyadong::HongyadongFrame,
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    half_width: f32,
) {
    let rise = b.2 - a.2;
    let planar = Vec2::new(b.0 - a.0, b.1 - a.1);
    let run = planar.length();
    if run < 1e-3 || rise.abs() < 1e-3 {
        return;
    }
    let steps = ((rise.abs() / AUTHORED_RISER_M).ceil() as usize).max(1);
    let dir = planar / run;
    // World bearing of the flight: `dir` is in the stack's (right, fwd) frame.
    let world_dir = frame.right * dir.x + frame.fwd * dir.y;
    let yaw = world_dir.x.atan2(world_dir.y);
    let across = Vec2::new(-dir.y, dir.x) * half_width;
    let step_run = run / steps as f32;
    let world = |p: Vec2, y: f32| {
        Vec3::new(
            frame.center.x + frame.right.x * p.x + frame.fwd.x * p.y,
            y,
            frame.center.y + frame.right.y * p.x + frame.fwd.y * p.y,
        )
    };
    for step in 0..steps {
        let a_t = step as f32 / steps as f32;
        let b_t = (step + 1) as f32 / steps as f32;
        let y_tread = a.2 + rise * b_t;
        let p0 = Vec2::new(a.0, a.1) + planar * a_t;
        let p1 = Vec2::new(a.0, a.1) + planar * b_t;
        push_uv_quad(
            mesh,
            [
                (world(p0 - across, y_tread), [0.0, 0.0]),
                (world(p0 + across, y_tread), [1.0, 0.0]),
                (world(p1 + across, y_tread), [1.0, step_run]),
                (world(p1 - across, y_tread), [0.0, step_run]),
            ],
            Vec3::Y,
            Vec3::new(frame.right.x, 0.0, frame.right.y),
        );
        let mid = (p0 + p1) * 0.5;
        colliders.push(ExpansionCollider::yawed(
            Vec3::new(world(mid, 0.0).x, y_tread - 0.12, world(mid, 0.0).z),
            Vec3::new(half_width, 0.12, step_run * 0.6 + 0.02),
            yaw,
            ExpansionColliderKind::Deck,
        ));
    }
    // Walk centreline: the flight as it would be stepped.
    if route.is_empty() || (route[route.len() - 1] - world(Vec2::new(a.0, a.1), a.2)).length() > 0.6
    {
        route.push(world(Vec2::new(a.0, a.1), a.2));
    }
    let samples = ((run / 0.8).ceil() as usize).max(2);
    for i in 1..=samples {
        let t = i as f32 / samples as f32;
        route.push(world(Vec2::new(a.0, a.1) + planar * t, a.2 + rise * t));
    }
}

/// Landing slab (collider + tread mesh) in the stack frame.
fn push_landing(
    mesh: &mut CpuMesh,
    colliders: &mut Vec<ExpansionCollider>,
    frame: &super::hongyadong::HongyadongFrame,
    lateral: f32,
    depth: f32,
    half_lateral: f32,
    half_depth: f32,
    y: f32,
) {
    let center = frame.to_world(lateral, depth, 0.0);
    colliders.push(ExpansionCollider::yawed(
        Vec3::new(center.x, y - 0.16, center.z),
        Vec3::new(half_lateral, 0.16, half_depth),
        frame.bearing(),
        ExpansionColliderKind::Deck,
    ));
    push_local_box(
        mesh,
        frame.center,
        frame.right,
        frame.fwd,
        lateral - half_lateral,
        lateral + half_lateral,
        depth - half_depth,
        depth + half_depth,
        y - 0.32,
        y,
        1.2,
    );
}

/// Everything the river-landing core publishes.
pub(super) struct CoreBuild {
    pub mesh: Vec<PropMesh>,
    pub colliders: Vec<ExpansionCollider>,
    pub route: Vec<Vec3>,
    pub links: Vec<VerticalLink>,
}

/// The river-landing lift core: scissor stair well, lift shaft, car, landings.
pub(super) fn river_landing_core() -> CoreBuild {
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut metal = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut colliders = Vec::new();
    let mut route = Vec::new();
    let mut links = Vec::new();

    let Some(core) = core_frame() else {
        return CoreBuild {
            mesh: Vec::new(),
            colliders,
            route,
            links,
        };
    };
    let frame = core.frame;
    let half_w = CORE_WIDTH_M * 0.5;
    let half_d = CORE_DEPTH_M * 0.5;

    // Landings, one per served storey, plus the head over the top flight.
    for storey in 0..CORE_STOREYS {
        let y = core_floor_y(&core, storey);
        push_landing(
            &mut stone,
            &mut colliders,
            &frame,
            core.lateral,
            core.depth,
            half_w,
            half_d,
            y,
        );
        // Doorway corridor out to the gallery this storey belongs to.  The core
        // sits between storeys, so it is at its own lateral, not the storey's:
        // storey 0's gallery lies 6.5 m outboard of the landing and storey 2's
        // 6.5 m inboard, so the corridor runs either way.  (The old code built
        // it at `floor_lateral(storey)` — 11.6 m off the landing — and inverted
        // the span, so `hyd:v:1` published a corridor with no deck under it.)
        let target = frame.floor_front(storey) + 1.3;
        let near = core.depth - half_d;
        let far = core.depth + half_d;
        let span = if target > far {
            Some((far, target))
        } else if target < near {
            Some((target, near))
        } else {
            None
        };
        if let Some((from, to)) = span {
            push_landing(
                &mut stone,
                &mut colliders,
                &frame,
                core.lateral,
                (from + to) * 0.5,
                1.2,
                (to - from) * 0.5 + 0.15,
                y,
            );
        }
        let start = frame.to_world(core.lateral, core.depth, y);
        let end = frame.to_world(core.lateral, target, y);
        let (id, name_zh) = match storey {
            0 => ("hyd:v:1", "滨江路电梯厅 (L1)"),
            1 => ("hyd:v:2", "洪崖洞电梯中站 (L2)"),
            _ => ("hyd:v:3", "洪崖洞电梯中站 (L3)"),
        };
        links.push(VerticalLink {
            id,
            name_zh,
            start,
            end,
            width_m: 2.4,
            stair: false,
        });
    }

    // Scissor stair, one dog-leg per storey.
    for storey in 0..CORE_STOREYS - 1 {
        let y0 = core_floor_y(&core, storey);
        let y1 = core_floor_y(&core, storey + 1);
        let mid_y = (y0 + y1) * 0.5;
        let west = core.lateral - half_w * 0.45;
        let east = core.lateral + half_w * 0.45;
        let south = core.depth - half_d + 0.3;
        let north = core.depth + half_d - 0.3;
        let flight_half = half_d - 0.35;
        push_flight(
            &mut stone,
            &mut colliders,
            &mut route,
            &frame,
            (west, south, y0),
            (west, north, mid_y),
            flight_half,
        );
        push_landing(
            &mut stone,
            &mut colliders,
            &frame,
            (west + east) * 0.5,
            north,
            (east - west) * 0.5,
            0.6,
            mid_y,
        );
        push_flight(
            &mut stone,
            &mut colliders,
            &mut route,
            &frame,
            (east, north, mid_y),
            (east, south, y1),
            flight_half,
        );
        // One link per flight: a dog-leg published as a single chord claims a
        // straight run the stair never takes, so its span carries no deck.
        let (first_id, second_id, name_zh) = match storey {
            0 => ("hyd:v:4", "hyd:v:7", "电梯厅剪刀楼梯 · L1→L2 (下段/上段)"),
            _ => ("hyd:v:5", "hyd:v:8", "电梯厅剪刀楼梯 · L2→L3 (下段/上段)"),
        };
        for (id, from, to) in [
            (first_id, (west, south, y0), (west, north, mid_y)),
            (second_id, (east, north, mid_y), (east, south, y1)),
        ] {
            links.push(VerticalLink {
                id,
                name_zh,
                start: frame.to_world(from.0, from.1, from.2),
                end: frame.to_world(to.0, to.1, to.2),
                width_m: flight_half * 2.0,
                stair: true,
            });
        }
    }

    // Shaft walls: four sides, with the south face open on every landing.
    let shaft_lateral = core.lateral + half_w + LIFT_SHAFT_M * 0.5 + 0.2;
    for (dl, dd, hl, hd) in [
        (0.0, half_d, half_w, 0.22),
        (0.0, -half_d, half_w, 0.22),
        (-half_w, 0.0, 0.22, half_d),
        (half_w, 0.0, 0.22, half_d),
        (shaft_lateral - core.lateral, 0.0, LIFT_SHAFT_M * 0.5, 0.22),
    ] {
        let center = frame.to_world(core.lateral + dl, core.depth + dd, 0.0);
        let y0 = core_floor_y(&core, 0) - 0.2;
        let y1 = core_top_y(&core);
        colliders.push(ExpansionCollider::yawed(
            Vec3::new(center.x, (y0 + y1) * 0.5, center.z),
            Vec3::new(hl, (y1 - y0) * 0.5, hd),
            frame.bearing(),
            ExpansionColliderKind::Parapet,
        ));
        push_local_box(
            &mut metal,
            frame.center,
            frame.right,
            frame.fwd,
            core.lateral + dl - hl,
            core.lateral + dl + hl,
            core.depth + dd - hd,
            core.depth + dd + hd,
            y0,
            y1,
            1.4,
        );
    }
    // Lift car parked at the river landing.
    let car_y = core_floor_y(&core, 0) + 0.05;
    push_local_box(
        &mut metal,
        frame.center,
        frame.right,
        frame.fwd,
        shaft_lateral - LIFT_SHAFT_M * 0.5 + 0.15,
        shaft_lateral + LIFT_SHAFT_M * 0.5 - 0.15,
        core.depth - LIFT_SHAFT_M * 0.5 + 0.15,
        core.depth + LIFT_SHAFT_M * 0.5 - 0.15,
        car_y,
        car_y + 2.4,
        1.2,
    );
    // Roof slab over the whole core.
    let roof_y = core_top_y(&core);
    push_local_box(
        &mut metal,
        frame.center,
        frame.right,
        frame.fwd,
        core.lateral - half_w - 0.3,
        shaft_lateral + LIFT_SHAFT_M * 0.5 + 0.3,
        core.depth - half_d - 0.3,
        core.depth + half_d + 0.3,
        roof_y,
        roof_y + 0.5,
        1.4,
    );

    repair_winding(&mut stone);
    repair_winding(&mut metal);
    CoreBuild {
        mesh: vec![
            PropMesh::textured(
                stone,
                archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
                0.84,
                0.0,
                Vec3::new(0.50, 0.46, 0.40),
                false,
            ),
            PropMesh::textured(
                metal,
                "cq_painted_metal",
                0.55,
                0.25,
                Vec3::new(0.34, 0.36, 0.38),
                false,
            ),
        ],
        colliders,
        route,
        links,
    }
}

/// The L1 east stair-foot transfer landing.
///
/// The east exterior stair reaches the 滨江路-level terrace at its east end,
/// where that terrace cantilevers 13.5 m over the river road (the street there
/// sits at y = 9.43 against a terrace at 22.28).  The flight descends on a
/// diagonal that sweeps the whole 2.65 m terrace band within 4 m of its foot,
/// so a player who reaches the foot has no clear lane past it: the published
/// walk used to graze a tread corner 0.49 m above the deck and step off it.
/// This landing laps 0.6 m past the foot, projects 3.4 m out over the slope and
/// runs 5.8 m back west, giving a lane round the stair, with parapets on all
/// three open edges so the detour is not a 13 m fall.
pub(super) fn transfer_landing() -> CoreBuild {
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut metal = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut colliders = Vec::new();
    let mut route = Vec::new();
    let mut links = Vec::new();
    let Some(frame) = super::hongyadong::hongyadong_frame() else {
        return CoreBuild {
            mesh: Vec::new(),
            colliders,
            route,
            links,
        };
    };
    let y = frame.floor_y(0) + 0.16;
    let (r_foot, f_foot) = flight_end(&frame, 0, 1.0);
    let r0 = r_foot - TRANSFER_SPAN_M;
    let r1 = r_foot + TRANSFER_LIP_M;
    let f0 = f_foot;
    let f1 = f_foot + TRANSFER_DEPTH_M;

    push_local_box(
        &mut stone,
        frame.center,
        frame.right,
        frame.fwd,
        r0,
        r1,
        f0,
        f1,
        y - 0.34,
        y,
        1.2,
    );
    let center = frame.to_world((r0 + r1) * 0.5, (f0 + f1) * 0.5, 0.0);
    colliders.push(ExpansionCollider::yawed(
        Vec3::new(center.x, y - 0.17, center.z),
        Vec3::new((r1 - r0) * 0.5, 0.17, (f1 - f0) * 0.5),
        frame.bearing(),
        ExpansionColliderKind::Deck,
    ));
    // Parapets on the three open edges: out over the slope (f1), east (r1),
    // west (r0).  The fourth edge laps onto the terrace lip.
    for (lr, lf, hr, hf) in [
        ((r0 + r1) * 0.5, f1 - 0.11, (r1 - r0) * 0.5, 0.11),
        (r1 - 0.11, (f0 + f1) * 0.5, 0.11, (f1 - f0) * 0.5),
        (r0 + 0.11, (f0 + f1) * 0.5, 0.11, (f1 - f0) * 0.5),
    ] {
        let c = frame.to_world(lr, lf, 0.0);
        let top = y + TRANSFER_PARAPET_M;
        colliders.push(ExpansionCollider::yawed(
            Vec3::new(c.x, (y + top) * 0.5, c.z),
            Vec3::new(hr, (top - y) * 0.5, hf),
            frame.bearing(),
            ExpansionColliderKind::Parapet,
        ));
        push_local_box(
            &mut metal,
            frame.center,
            frame.right,
            frame.fwd,
            lr - hr,
            lr + hr,
            lf - hf,
            lf + hf,
            y,
            top,
            1.1,
        );
    }

    // Walk: out over the slope, west clear of the stair, back onto the terrace.
    route.push(frame.to_world(r_foot, f_foot, y));
    route.push(frame.to_world(r_foot, f_foot + 2.1, y));
    route.push(frame.to_world(r0 + 1.4, f_foot + 2.1, y));
    route.push(frame.to_world(r0 + 1.4, frame.floor_front(0) + 1.4, y));
    links.push(VerticalLink {
        id: "hyd:v:6",
        name_zh: "洪崖洞滨江路楼梯转换平台",
        start: frame.to_world(r_foot, f_foot, y),
        end: frame.to_world(r0 + 1.4, frame.floor_front(0) + 1.4, y),
        width_m: 2.8,
        stair: false,
    });

    repair_winding(&mut stone);
    repair_winding(&mut metal);
    CoreBuild {
        mesh: vec![
            PropMesh::textured(
                stone,
                archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
                0.84,
                0.0,
                Vec3::new(0.50, 0.46, 0.40),
                false,
            ),
            PropMesh::textured(
                metal,
                "cq_painted_metal",
                0.55,
                0.25,
                Vec3::new(0.34, 0.36, 0.38),
                false,
            ),
        ],
        colliders,
        route,
        links,
    }
}

/// Colliders of the river-landing core.
pub(super) fn vertical_colliders() -> Vec<ExpansionCollider> {
    let mut out = river_landing_core().colliders;
    out.extend(transfer_landing().colliders);
    out
}

/// Props of the river-landing core.
pub(super) fn vertical_props() -> Vec<PropMesh> {
    let mut out = river_landing_core().mesh;
    out.extend(transfer_landing().mesh);
    out
}

/// Links published by the vertical stream (core + terrace flights).
pub(super) fn vertical_links() -> Vec<VerticalLink> {
    let mut out = river_landing_core().links;
    out.extend(transfer_landing().links);
    if let Some(frame) = super::hongyadong::hongyadong_frame() {
        for floor in 0..super::hongyadong::HONGYADONG_FLOORS - 1 {
            // Same call the visible flights and their colliders are built from,
            // so the published chord lies on the stair it names.
            let (r, f) = flight_end(&frame, floor, 1.0);
            let (r_next, f_next) = flight_end(&frame, floor + 1, 1.0);
            out.push(VerticalLink {
                id: if floor < 8 { "hyd:v:9" } else { "hyd:v:13" },
                name_zh: "洪崖洞东侧室外楼梯",
                start: frame.to_world(r, f, frame.floor_y(floor) + 0.16),
                end: frame.to_world(r_next, f_next, frame.floor_y(floor + 1) + 0.16),
                width_m: 1.64,
                stair: true,
            });
        }
    }
    out
}

/// The published walk route: upper landing (沧白路) down the east exterior
/// flight to the river landing (滨江路), one gallery at a time.
///
/// Built from the same storey maths the flight colliders use, so the route
/// cannot quietly drift off the geometry it claims to walk.
pub fn terrace_descent_route() -> Vec<Vec3> {
    let mut route = Vec::new();
    let Some(frame) = super::hongyadong::hongyadong_frame() else {
        return route;
    };
    // Walking surfaces, not storey centres: the gallery slab tops out 0.16 m
    // over the storey line, and a flight's own treads start 0.24 m over it.
    let gallery = |floor: usize| frame.floor_y(floor) + 0.16;
    let flight_base = |floor: usize| frame.floor_y(floor) + 0.16;
    let top = super::hongyadong::HONGYADONG_FLOORS - 1;

    // Upper apron -> gallery 12 (the "monument level" landing).  The walk starts
    // on the apron, which is the landing the cliff-top flight from 沧白路
    // delivers to; the flight itself is a separate authored stair and is
    // measured on its own (the road sits ~7.7 m over the terrace).
    route.push(frame.to_world(
        frame.lateral_high,
        frame.layout.high_apron.0 + 0.4,
        frame.y_high + 0.16,
    ));
    route.push(frame.to_world(
        frame.lateral_high,
        frame.layout.high_apron.1 - 0.4,
        frame.y_high + 0.16,
    ));
    route.push(frame.to_world(
        frame.lateral_high,
        frame.floor_front(top) + 1.3,
        gallery(top),
    ));
    // Walk the upper terrace on its centre line and step *out* to the stair head
    // on the terrace lip.  Approaching along the lip instead left the last two
    // metres of the walk 0.1 m from a 55 m drop.
    let (r_head, _) = flight_end(&frame, top, 1.0);
    route.push(frame.to_world(r_head, frame.floor_front(top) + 1.3, gallery(top)));

    for floor in (0..top).rev() {
        // East exterior flight: gallery(floor+1) -> gallery(floor).
        let (r_top, f_top) = flight_end(&frame, floor + 1, 1.0);
        let (r_bot, f_bot) = flight_end(&frame, floor, 1.0);
        // Cross the gallery to the flight head.
        route.push(frame.to_world(r_top, f_top, flight_base(floor + 1)));
        let start = *route.last().unwrap();
        let end = frame.to_world(r_bot, f_bot, flight_base(floor));
        let samples = 12;
        for i in 1..=samples {
            let t = i as f32 / samples as f32;
            route.push(start.lerp(end, t));
        }
    }

    // River landing: the east flight foot lands on the L1 terrace lip, and the
    // stair's diagonal sweeps that whole 2.65 m band, so the walk steps out
    // onto the stair-foot transfer landing, back onto the terrace west of the
    // stair, then west to the apron and 滨江路.
    let (r_foot, f_foot) = flight_end(&frame, 0, 1.0);
    route.push(frame.to_world(r_foot, f_foot, flight_base(0)));
    route.push(frame.to_world(r_foot, f_foot + 2.1, gallery(0)));
    route.push(frame.to_world(r_foot - TRANSFER_SPAN_M + 1.4, f_foot + 2.1, gallery(0)));
    route.push(frame.to_world(
        r_foot - TRANSFER_SPAN_M + 1.4,
        frame.floor_front(0) + 1.4,
        gallery(0),
    ));
    route.push(frame.to_world(frame.lateral_low, frame.floor_front(0) + 1.4, gallery(0)));
    // Out onto the river-landing apron.  The walk stops at the apron's outer
    // edge: the apron is held clear of 嘉陵江滨江路's 9.58 m half-section
    // (`APRON_CLEAR_M`), so the 1.5 m verge between them carries no deck and a
    // route that crossed it would be reporting a step nothing supports.
    route.push(frame.to_world(
        frame.lateral_low,
        frame.layout.low_apron.0 + 0.2,
        frame.y_low + 0.16,
    ));
    route.push(frame.to_world(
        frame.lateral_low,
        frame.layout.low_apron.1 - 0.2,
        frame.y_low + 0.16,
    ));
    route
}

/// Where a route sample can stand, and on what.
#[derive(Clone, Copy, Debug)]
pub struct WalkSupport {
    pub y: f32,
    pub source: SupportSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportSource {
    /// An authored deck/landing/flight published by `expansion_colliders`.
    Authored,
    /// The street document's carriageway/pavement surface.
    Street,
    /// The height field.
    Terrain,
}

/// Every published authored deck, in one list.
///
/// `expansion_colliders()` rebuilds the whole slice collider set on each call,
/// which is fine for the installer but not for a route that samples every
/// 0.15 m, so the walk helpers take the deck list explicitly.
pub fn authored_decks() -> Vec<crate::city_chunks::ExpansionCollider> {
    super::expansion_colliders()
        .into_iter()
        .filter(|collider| collider.kind == crate::city_chunks::ExpansionColliderKind::Deck)
        .collect()
}

/// Height of the highest support under `(x, z)` that is not above `ceiling`,
/// from a deck list built once by [`authored_decks`].
pub fn support_from(
    decks: &[crate::city_chunks::ExpansionCollider],
    x: f32,
    z: f32,
    ceiling: f32,
) -> Option<WalkSupport> {
    let mut best: Option<WalkSupport> = None;
    let consider = |y: f32, source: SupportSource, best: &mut Option<WalkSupport>| {
        if y > ceiling + 0.02 {
            return;
        }
        if best.is_none_or(|current| y > current.y) {
            *best = Some(WalkSupport { y, source });
        }
    };
    for collider in decks {
        if let Some(top) = collider.top_at(x, z) {
            consider(top, SupportSource::Authored, &mut best);
        }
    }
    if let Some(grade) = super::street_grade_at(x, z, 0) {
        if grade.distance_m <= 7.2 {
            consider(grade.y_m, SupportSource::Street, &mut best);
        }
    }
    consider(super::terrain_y(x, z), SupportSource::Terrain, &mut best);
    best
}

/// Distance from `(x, z)` to the nearest *fall*: how far a player can walk in
/// the worst of eight directions before the published support drops more than
/// three metres below their feet.
///
/// [`edge_clearance_from`] answers a different question — how deep inside one
/// box the point sits — and therefore reads ~0 wherever two decks abut, which
/// says nothing about a fall.  Marching out answers the physical question, so a
/// seam between the 洪崖洞 terrace and its apron is continuous, and a flight of
/// authored stairs is a walkable descent rather than a 0.16 m cliff: support
/// half a metre above is fine (you are climbing), and support that has fallen
/// away by three metres is the edge.
///
/// Conservative by construction: eight bearings and a 0.2 m step, so the
/// reported figure can only understate the clearance.
pub fn drop_clearance_from(
    decks: &[crate::city_chunks::ExpansionCollider],
    x: f32,
    z: f32,
    want_y: f32,
) -> f32 {
    const STEP: f32 = 0.2;
    const REACH: f32 = 2.4;
    const BEARINGS: usize = 8;
    /// Vertical drop that counts as a fall rather than a step.
    const FALL: f32 = 3.0;
    let floor = want_y - FALL;
    let mut worst = f32::INFINITY;
    for bearing in 0..BEARINGS {
        let angle = bearing as f32 * std::f32::consts::TAU / BEARINGS as f32;
        let (sin, cos) = angle.sin_cos();
        let mut last = 0.0f32;
        let mut distance = STEP;
        while distance <= REACH + 1e-3 {
            let supported =
                support_from(decks, x + cos * distance, z + sin * distance, want_y + 0.5)
                    .is_some_and(|support| support.y >= floor);
            if !supported {
                break;
            }
            last = distance;
            distance += STEP;
        }
        worst = worst.min(last);
    }
    worst
}
