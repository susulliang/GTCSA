//! v0.2.1 Central expansion: Des Voeux Road Central, Mid-Levels covered escalator /
//! skybridge mall and Queen's Road -> Lan Kwai Fong granite stair district.
//!
//! Map-only module.  It consumes the existing batching / collider helpers from
//! `map_hk_cyberpunk` and never touches gameplay, renderer shaders or networking.

use std::f32::consts::{FRAC_PI_2, PI};

use engine_core::{Aabb, MaterialKind};
use engine_physics::{DestructionSystem, HybridPhysicsWorld};
use engine_render::{CpuMesh, GpuMesh, LocalLightGpu, Renderer};
use glam::{Mat4, Quat, Vec2, Vec3};

use super::v021_anchors as anchors;
use super::v021_wedges;
use super::v022_gta_anchors as gta;
use super::{
    HkMats, StaticBatcher, add_cyber_streetlamp, add_stair_flight, add_steel_guardrail, push_box,
    push_destructible_box,
};
use crate::map_de_snow::{PropMeshInstance, StaticBox};

pub(super) struct DistrictCtx<'a> {
    pub renderer: &'a mut Renderer,
    pub physics: &'a mut HybridPhysicsWorld,
    pub destruction: &'a mut DestructionSystem,
    pub static_boxes: &'a mut Vec<StaticBox>,
    pub static_aabbs: &'a mut Vec<Aabb>,
    pub roof_aabbs: &'a mut Vec<Aabb>,
    pub indoor_zones: &'a mut Vec<Aabb>,
    pub prop_visuals: &'a mut Vec<PropMeshInstance>,
    pub map_lamps: &'a mut Vec<LocalLightGpu>,
    pub batcher: &'a mut StaticBatcher,
    pub mats: &'a HkMats,
    pub box_cpu: &'a CpuMesh,
    pub sign_cpu: &'a CpuMesh,
    pub bevel_cpu: &'a CpuMesh,
    pub cyl_cpu: &'a CpuMesh,
    pub canopy_cpu: &'a CpuMesh,
}

impl<'a> DistrictCtx<'a> {
    pub(super) fn solid(
        &mut self,
        center: Vec3,
        half: Vec3,
        mat: MaterialKind,
        mat_id: usize,
        tint: Vec3,
        is_roof: bool,
    ) {
        push_box(
            self.physics,
            self.static_boxes,
            self.static_aabbs,
            self.roof_aabbs,
            self.prop_visuals,
            center,
            half,
            mat,
            mat_id,
            tint,
            None,
            is_roof,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn destruct(
        &mut self,
        center: Vec3,
        half: Vec3,
        mat: MaterialKind,
        mat_id: usize,
        tint: Vec3,
        uv: Vec2,
        segs: [usize; 3],
        is_roof: bool,
    ) {
        push_destructible_box(
            self.physics,
            self.renderer,
            self.destruction,
            self.static_aabbs,
            self.roof_aabbs,
            center,
            half,
            mat,
            mat_id,
            tint,
            uv,
            segs,
            is_roof,
        );
    }

    pub(super) fn prim_d(
        &mut self,
        cpu: &CpuMesh,
        mat: MaterialKind,
        mat_id: usize,
        model: Mat4,
        tint: Vec3,
    ) {
        self.batcher
            .push_destructible(cpu, mat, mat_id, model, tint);
    }

    pub(super) fn prim_s(&mut self, cpu: &CpuMesh, mat_id: usize, model: Mat4, tint: Vec3) {
        self.batcher.push_static(cpu, mat_id, model, tint);
    }

    pub(super) fn lamp(&mut self, pos: Vec3, radius: f32, color: Vec3, intensity: f32) {
        if self.map_lamps.len() < 64 {
            self.map_lamps.push(LocalLightGpu {
                pos_radius: [pos.x, pos.y, pos.z, radius],
                color_int: [color.x, color.y, color.z, intensity],
            });
        }
    }

    pub(super) fn stair(&mut self, start: Vec3, end: Vec3, width: f32, steps: usize) {
        add_stair_flight(
            self.physics,
            self.batcher,
            self.bevel_cpu,
            MaterialKind::Metal,
            self.mats.dark_steel,
            start,
            end,
            width,
            steps,
        );
    }

    pub(super) fn rail(&mut self, a: Vec3, b: Vec3) {
        add_steel_guardrail(self.batcher, self.cyl_cpu, self.mats.dark_steel, a, b);
    }
    fn streetlamp(&mut self, pos: Vec3, dir_x: f32, cyan: bool) {
        add_cyber_streetlamp(
            self.batcher,
            self.cyl_cpu,
            self.bevel_cpu,
            self.mats.dark_steel,
            if cyan {
                self.mats.cyan_glow
            } else {
                self.mats.warm_glow
            },
            pos,
            dir_x,
        );
    }

    pub(super) fn indoor(&mut self, aabb: Aabb) {
        self.indoor_zones.push(aabb);
    }
}

fn rot_y(yaw: f32) -> Mat4 {
    Mat4::from_rotation_y(yaw)
}

fn facade_yaw(face: Vec2) -> f32 {
    face.x.atan2(face.y)
}

fn facade_metrics(half: Vec2, fdir: Vec2) -> (f32, f32) {
    let edge = half.x * fdir.x.abs() + half.y * fdir.y.abs();
    let span = half.x * fdir.y.abs() + half.y * fdir.x.abs();
    (edge, span)
}

/// Horizontal wall on either the X or Z axis, split around door/bridge openings.
#[allow(clippy::too_many_arguments)]
pub(super) fn wall_with_gaps(
    ctx: &mut DistrictCtx,
    along_x: bool,
    fixed: f32,
    run0: f32,
    run1: f32,
    y0: f32,
    y1: f32,
    gaps: &[(f32, f32)],
    thickness: f32,
    mat_id: usize,
    tint: Vec3,
) {
    let mut cuts: Vec<(f32, f32)> = gaps
        .iter()
        .copied()
        .filter(|&(a, b)| b > run0 && a < run1)
        .map(|(a, b)| (a.max(run0), b.min(run1)))
        .collect();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cursor = run0;
    for (a, b) in cuts {
        if a > cursor + 0.05 {
            add_wall_segment(
                ctx, along_x, fixed, cursor, a, y0, y1, thickness, mat_id, tint,
            );
        }
        cursor = cursor.max(b);
    }
    if run1 > cursor + 0.05 {
        add_wall_segment(
            ctx, along_x, fixed, cursor, run1, y0, y1, thickness, mat_id, tint,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn add_wall_segment(
    ctx: &mut DistrictCtx,
    along_x: bool,
    fixed: f32,
    a: f32,
    b: f32,
    y0: f32,
    y1: f32,
    thickness: f32,
    mat_id: usize,
    tint: Vec3,
) {
    let mid = (a + b) * 0.5;
    let half_run = (b - a) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hy = (y1 - y0) * 0.5;
    if half_run <= 0.02 || hy <= 0.02 {
        return;
    }
    let (center, half) = if along_x {
        (
            Vec3::new(mid, cy, fixed),
            Vec3::new(half_run, hy, thickness * 0.5),
        )
    } else {
        (
            Vec3::new(fixed, cy, mid),
            Vec3::new(thickness * 0.5, hy, half_run),
        )
    };
    ctx.solid(center, half, MaterialKind::Concrete, mat_id, tint, false);
}

// ---------------------------------------------------------------------------
// Glass curtain-wall window module
// ---------------------------------------------------------------------------
//
// `assets/textures/hk_megablock_glass/albedo.png` is an 8x8 grid of windows per
// tile, and nothing in `pbr.wgsl` rescales it: every pane shows the whole tile
// unless the *mesh* UVs are scaled.  Phase 3b therefore sizes the UVs from the
// world module below, so a storey reads as a storey instead of a 0.7 m strip.

/// Window columns baked into the glass albedo tile.
pub(super) const GLASS_TILE_COLS: f32 = 8.0;
/// Window rows baked into the glass albedo tile.
pub(super) const GLASS_TILE_ROWS: f32 = 8.0;
/// Mullion / window bay width on the facade (m).
pub(super) const GLASS_BAY: f32 = 1.6;
/// Glazing band height inside one storey (m).
pub(super) const GLASS_BAND: f32 = 2.6;
/// Storey module: glazing band plus its spandrel (m).
pub(super) const GLASS_STOREY: f32 = 3.0;
/// World size of one texture tile (m).
pub(super) const GLASS_TILE_W: f32 = GLASS_TILE_COLS * GLASS_BAY;
pub(super) const GLASS_TILE_H: f32 = GLASS_TILE_ROWS * GLASS_BAND;
/// Share of a window row the lit pane occupies in the albedo.
#[allow(dead_code)] // consumed by the glass module validation tests
pub(super) const GLASS_PANE_RATIO: f32 = 0.72;

/// UV repeat for a glazed panel `w` x `h` metres wide so its windows land on
/// the 1.6 x 2.6 m module (one texture row per storey band).
pub(super) fn glass_uv(w: f32, h: f32) -> Vec2 {
    Vec2::new(w.max(0.01) / GLASS_TILE_W, h.max(0.01) / GLASS_TILE_H)
}

/// Unit box carrying per-panel glass UVs, phase-shifted so neighbouring panels
/// sample different lit windows without changing the module size.
pub(super) fn glass_pane_mesh(w: f32, h: f32, phase: Vec2) -> CpuMesh {
    let mut cpu = GpuMesh::unit_box_cpu(glass_uv(w, h));
    for v in &mut cpu.verts {
        v.uv[0] += phase.x;
        v.uv[1] += phase.y;
    }
    cpu
}

/// Unit box that shows exactly one window cell of the glass albedo — used for
/// single-window facets (balcony bays, small apertures).
pub(super) fn glass_cell_mesh(col: f32, row: f32) -> CpuMesh {
    let mut cpu = GpuMesh::unit_box_cpu(Vec2::splat(1.0 / GLASS_TILE_COLS));
    for v in &mut cpu.verts {
        v.uv[0] += col / GLASS_TILE_COLS;
        v.uv[1] += row / GLASS_TILE_ROWS;
    }
    cpu
}

/// World floor-to-floor height recovered from a UV scale, in metres.
#[allow(dead_code)] // consumed by the glass module validation tests
pub(super) fn glass_storey_from_uv(facade_h: f32, uv_y: f32) -> f32 {
    let row_h = (facade_h / uv_y.max(1e-4)) / GLASS_TILE_ROWS;
    row_h + (GLASS_STOREY - GLASS_BAND)
}

/// One glazed panel whose UVs keep the 1.6 x 2.6 m window module, phase
/// shifted so neighbouring panels light different windows.
#[allow(clippy::too_many_arguments)]
pub(super) fn glass_band(
    ctx: &mut DistrictCtx,
    base: Mat4,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    phase: f32,
    mat_id: usize,
    tint: Vec3,
) {
    let width = (x1 - x0).max(0.4);
    let height = (y1 - y0).max(0.4);
    let mesh = glass_pane_mesh(width, height, Vec2::new(phase.fract(), 0.0));
    let m = base
        * Mat4::from_translation(Vec3::new((x0 + x1) * 0.5, (y0 + y1) * 0.5, 0.0))
        * Mat4::from_scale(Vec3::new(width, height, 0.10));
    ctx.prim_d(&mesh, MaterialKind::Glass, mat_id, m, tint);
}

/// Glazed curtain wall on the 3.0 m storey / 1.6 m bay module: one lit glass
/// band plus its spandrel per storey, phase-shifted per floor.  Returns the
/// number of storeys drawn.
#[allow(clippy::too_many_arguments)]
pub(super) fn glass_curtain_wall(
    ctx: &mut DistrictCtx,
    base: Mat4,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    mat_id: usize,
    tint: Vec3,
) -> usize {
    let storeys = (((y1 - y0) / GLASS_STOREY).round() as usize).max(1);
    let storey_h = (y1 - y0) / storeys as f32;
    let band_h = storey_h * (GLASS_BAND / GLASS_STOREY);
    for s in 0..storeys {
        let y_band = y0 + s as f32 * storey_h;
        glass_band(
            ctx,
            base,
            x0,
            x1,
            y_band,
            y_band + band_h,
            s as f32 * 0.37,
            mat_id,
            tint,
        );
        let spandrel_h = storey_h - band_h;
        if spandrel_h > 0.05 {
            let sp =
                base * Mat4::from_translation(Vec3::new(
                    (x0 + x1) * 0.5,
                    y_band + band_h + spandrel_h * 0.5,
                    -0.02,
                )) * Mat4::from_scale(Vec3::new(x1 - x0, spandrel_h, 0.18));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                sp,
                Vec3::splat(0.40),
            );
        }
    }
    storeys
}

/// Decorative glass curtain grid over a facade run.
#[allow(clippy::too_many_arguments)]
fn glass_panel_grid(
    ctx: &mut DistrictCtx,
    base: Mat4,
    local_x0: f32,
    local_x1: f32,
    y0: f32,
    y1: f32,
    cols: usize,
    rows: usize,
    mat_id: usize,
    tint: Vec3,
) {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let cw = (local_x1 - local_x0) / cols as f32;
    let ch = (y1 - y0) / rows as f32;
    for r in 0..rows {
        for c in 0..cols {
            let x = local_x0 + (c as f32 + 0.5) * cw;
            let y = y0 + (r as f32 + 0.5) * ch;
            let (pw, ph) = (cw * 0.86, ch * 0.80);
            // Storey-scaled UVs with a per-pane window phase so the tile does
            // not shrink to 0.3 m panes inside each grid cell.
            let phase = Vec2::new(
                ((c * 3 + r * 5) % 8) as f32 / 8.0,
                ((c * 5 + r * 2) % 8) as f32 / 8.0,
            );
            let mesh = glass_pane_mesh(pw, ph, phase);
            let m = base
                * Mat4::from_translation(Vec3::new(x, y, 0.0))
                * Mat4::from_scale(Vec3::new(pw, ph, 0.10));
            ctx.prim_d(&mesh, MaterialKind::Glass, mat_id, m, tint);
        }
    }
}

/// Round-arched stone arcade built from individual voussoir blocks.
#[allow(clippy::too_many_arguments)]
fn stone_arch(
    ctx: &mut DistrictCtx,
    base: Mat4,
    center_x: f32,
    spring_y: f32,
    radius: f32,
    depth: f32,
    mat_id: usize,
    tint: Vec3,
) {
    let blocks = 9usize;
    for i in 0..blocks {
        let ang = PI * (i as f32 + 0.5) / blocks as f32;
        let lx = center_x + radius * ang.cos();
        let ly = spring_y + radius * ang.sin();
        let m = base
            * Mat4::from_translation(Vec3::new(lx, ly, 0.0))
            * Mat4::from_rotation_z(ang + FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(radius * PI / blocks as f32 * 1.12, 0.34, depth));
        ctx.prim_d(ctx.bevel_cpu, MaterialKind::Concrete, mat_id, m, tint);
    }
    // Keystone
    let m = base
        * Mat4::from_translation(Vec3::new(center_x, spring_y + radius + 0.18, 0.0))
        * Mat4::from_scale(Vec3::new(0.58, 0.72, depth * 1.08));
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Concrete,
        mat_id,
        m,
        tint * 1.06,
    );
}

fn escalator_handrail(ctx: &mut DistrictCtx, a: Vec3, b: Vec3, offset: Vec3, mat_id: usize) {
    let a = a + offset;
    let b = b + offset;
    let d = b - a;
    let len = d.length();
    if len < 0.3 {
        return;
    }
    let rot = Quat::from_rotation_arc(Vec3::Y, d / len);
    let m = Mat4::from_translation((a + b) * 0.5)
        * Mat4::from_quat(rot)
        * Mat4::from_scale(Vec3::new(0.07, len, 0.07));
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Metal,
        mat_id,
        m,
        Vec3::splat(0.55),
    );
    // Glass balustrade under the handrail.
    let horiz = Vec3::new(d.x, 0.0, d.z);
    let hlen = horiz.length();
    if hlen > 0.3 {
        let yaw = horiz.x.atan2(horiz.z);
        let m = Mat4::from_translation((a + b) * 0.5 - Vec3::Y * 0.55)
            * rot_y(yaw)
            * Mat4::from_scale(Vec3::new(0.06, 1.0, hlen));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.glass,
            m,
            Vec3::new(0.55, 0.82, 0.95),
        );
    }
}

/// Covered escalator with visible treads, glass canopy and a smooth invisible wedge.
fn covered_escalator(
    ctx: &mut DistrictCtx,
    start: Vec3,
    end: Vec3,
    width: f32,
    canopy: bool,
    label: &str,
) {
    let delta = end - start;
    let horiz = Vec3::new(delta.x, 0.0, delta.z);
    let run = horiz.length();
    if run < 2.0 {
        return;
    }
    let fwd = horiz / run;
    let yaw = fwd.x.atan2(fwd.z);
    let steps = (run / 0.52).ceil().max(8.0) as usize;
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let p = start + delta * t;
        let m = Mat4::from_translation(p)
            * rot_y(yaw)
            * Mat4::from_scale(Vec3::new(width * 0.92, 0.15, 0.58));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            m,
            Vec3::new(0.62, 0.66, 0.72),
        );
    }
    let deg = v021_wedges::add_climb_wedge(
        ctx.physics,
        start,
        end,
        width * 0.94,
        MaterialKind::Metal,
        0.05,
    );
    eprintln!("[HK v0.2.1] {label}: {deg:.1}° smooth wedge, {steps} visible treads");

    let side = Vec3::new(fwd.z, 0.0, -fwd.x) * (width * 0.5 - 0.06);
    for s in [-1.0f32, 1.0] {
        escalator_handrail(ctx, start, end, side * s, ctx.mats.dark_steel);
        // Bottom skirt so the balustrade also blocks the player from stepping off.
        let a = start + side * s - Vec3::Y * 0.02;
        let b = end + side * s - Vec3::Y * 0.02;
        let m = Mat4::from_translation((a + b) * 0.5)
            * rot_y(yaw)
            * Mat4::from_scale(Vec3::new(0.12, 0.24, run));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            m,
            Vec3::splat(0.5),
        );
        // Warm guide-light along the balustrade.
        let d = (b - a).normalize_or_zero();
        let glow = Mat4::from_translation((a + b) * 0.5 + Vec3::Y * 0.22)
            * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, d))
            * Mat4::from_scale(Vec3::new(0.06, d.length(), 0.06));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.warm_glow,
            glow,
            Vec3::new(2.2, 1.5, 0.8),
        );
    }

    // Support columns under the incline.
    let cols = (run / 6.0).floor().max(1.0) as usize;
    for i in 1..=cols {
        let t = i as f32 / (cols + 1) as f32;
        let p = start + delta * t;
        if p.y > 0.8 {
            let h = p.y * 0.5;
            ctx.solid(
                Vec3::new(p.x, h, p.z),
                Vec3::new(0.24, h, 0.24),
                MaterialKind::Concrete,
                ctx.mats.concrete,
                Vec3::splat(0.55),
                false,
            );
        }
    }

    if canopy {
        let roof_y = 3.15;
        let segs = (run / 2.6).ceil().max(2.0) as usize;
        for i in 0..segs {
            let t = (i as f32 + 0.5) / segs as f32;
            let p = start + delta * t + Vec3::Y * roof_y;
            let m = Mat4::from_translation(p)
                * rot_y(yaw)
                * Mat4::from_scale(Vec3::new(width + 0.9, 0.07, run / segs as f32 * 1.04));
            ctx.prim_d(
                ctx.sign_cpu,
                MaterialKind::Glass,
                ctx.mats.megablock_glass,
                m,
                Vec3::new(0.48, 0.72, 0.92),
            );
        }
        for s in [-1.0f32, 1.0] {
            let p = start + side * s;
            let m = Mat4::from_translation(p + Vec3::Y * 1.6)
                * rot_y(yaw)
                * Mat4::from_scale(Vec3::new(0.10, 3.2, 0.10));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                m,
                Vec3::splat(0.5),
            );
        }
        let ribs = (run / 3.4).ceil().max(2.0) as usize;
        for i in 0..=ribs {
            let t = i as f32 / ribs as f32;
            let p = start + delta * t + Vec3::Y * roof_y;
            let m = Mat4::from_translation(p)
                * rot_y(yaw)
                * Mat4::from_scale(Vec3::new(width + 1.0, 0.12, 0.12));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                m,
                Vec3::splat(0.52),
            );
        }
    }
}

/// Steel-and-glass tube footbridge along X.  Side glass is destructible, the lower
/// parapet and deck are solid, and ribs read as a structural tube.
fn steel_glass_skybridge(ctx: &mut DistrictCtx, a: Vec3, b: Vec3, width: f32, clear_h: f32) {
    let len = (b.x - a.x).abs().max(1.0);
    let cx = (a.x + b.x) * 0.5;
    let cz = (a.z + b.z) * 0.5;
    let y = a.y.max(b.y);
    // Deck
    ctx.solid(
        Vec3::new(cx, y - 0.16, cz),
        Vec3::new(len * 0.5, 0.16, width * 0.5),
        MaterialKind::Concrete,
        ctx.mats.concrete,
        Vec3::splat(0.72),
        false,
    );
    // Solid kick plates
    for side in [-1.0f32, 1.0] {
        ctx.solid(
            Vec3::new(cx, y + 0.36, cz + side * (width * 0.5 - 0.06)),
            Vec3::new(len * 0.5, 0.36, 0.08),
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            Vec3::splat(0.5),
            false,
        );
        // Glass wall above the kick plate.
        let m = Mat4::from_translation(Vec3::new(
            cx,
            y + clear_h * 0.58,
            cz + side * (width * 0.5 - 0.06),
        )) * Mat4::from_scale(Vec3::new(len, clear_h * 0.72, 0.07));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.megablock_glass,
            m,
            Vec3::new(0.55, 0.82, 1.02),
        );
        // Handrail
        let rail =
            Mat4::from_translation(Vec3::new(cx, y + 1.05, cz + side * (width * 0.5 - 0.10)))
                * Mat4::from_rotation_z(FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(0.06, len, 0.06));
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            rail,
            Vec3::splat(0.55),
        );
    }
    // Roof glass + edge beams
    let roof = Mat4::from_translation(Vec3::new(cx, y + clear_h, cz))
        * Mat4::from_scale(Vec3::new(len, 0.08, width * 0.62));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.megablock_glass,
        roof,
        Vec3::new(0.42, 0.68, 0.9),
    );
    for side in [-1.0f32, 1.0] {
        let beam = Mat4::from_translation(Vec3::new(
            cx,
            y + clear_h - 0.14,
            cz + side * (width * 0.5 - 0.04),
        )) * Mat4::from_scale(Vec3::new(len, 0.22, 0.18));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            beam,
            Vec3::splat(0.52),
        );
    }
    // Tube ribs every ~2 m: vertical posts, top beam, diagonal braces.
    let ribs = (len / 2.0).ceil().max(2.0) as usize;
    for i in 0..=ribs {
        let t = i as f32 / ribs as f32;
        let x = cx - len * 0.5 + t * len;
        for side in [-1.0f32, 1.0] {
            let z = cz + side * (width * 0.5 - 0.05);
            let post = Mat4::from_translation(Vec3::new(x, y + clear_h * 0.5, z))
                * Mat4::from_scale(Vec3::new(0.16, clear_h, 0.16));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                post,
                Vec3::splat(0.5),
            );
            let brace = Mat4::from_translation(Vec3::new(x, y + clear_h * 0.55, z))
                * Mat4::from_rotation_x(side * 0.72)
                * Mat4::from_scale(Vec3::new(0.09, clear_h * 0.75, 0.09));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                brace,
                Vec3::splat(0.48),
            );
        }
        let top = Mat4::from_translation(Vec3::new(x, y + clear_h + 0.18, cz))
            * Mat4::from_scale(Vec3::new(0.18, 0.16, width + 0.4));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            top,
            Vec3::splat(0.5),
        );
    }
    // Warm strip lighting running under the roof.
    let strip = Mat4::from_translation(Vec3::new(cx, y + clear_h - 0.28, cz))
        * Mat4::from_scale(Vec3::new(len * 0.92, 0.05, 0.16));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.warm_glow,
        strip,
        Vec3::new(2.6, 1.8, 0.9),
    );
}

/// Rail head height of the tram track mesh (`y = 0.055` centre, `0.035` tall).
const TRAM_RAIL_HEAD_Y: f32 = 0.0725;
/// Unit cylinder radius `0.5` scaled by `0.55` on the bogie wheel mesh.
const TRAM_WHEEL_R: f32 = 0.275;
/// Bogie axle height above the tram origin.
const TRAM_BOGIE_Y: f32 = 0.42;
/// Half of the `1.435 m` rail gauge: the rail pair sits at `track_z +/- this`.
const TRAM_GAUGE_HALF: f32 = 0.7175;
/// Parked tram origin: the bogie wheels land exactly on the rail head.
const TRAM_PARKED_Y: f32 = TRAM_RAIL_HEAD_Y + TRAM_WHEEL_R - TRAM_BOGIE_Y;

/// Parked double-decker tram built from solid body masses + destructible glazing.
fn double_decker_tram(ctx: &mut DistrictCtx, center: Vec3, yaw: f32) {
    let base = Mat4::from_translation(center) * rot_y(yaw);
    // Body masses (solid, act as cover on the tram tracks).
    let body_tint = Vec3::new(0.18, 0.42, 0.28);
    // Bogies / wheels
    for &ox in &[-4.4f32, 4.4] {
        for &sz in &[-TRAM_GAUGE_HALF, TRAM_GAUGE_HALF] {
            let m = base
                * Mat4::from_translation(Vec3::new(ox, TRAM_BOGIE_Y, sz))
                * Mat4::from_rotation_x(FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(0.55, 0.22, 0.55));
            ctx.prim_d(
                ctx.cyl_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                m,
                Vec3::splat(0.35),
            );
        }
    }
    ctx.solid(
        center + Vec3::Y * 1.55,
        Vec3::new(6.4, 1.25, 1.18),
        MaterialKind::Metal,
        ctx.mats.corrugated,
        body_tint,
        false,
    );
    ctx.solid(
        center + Vec3::Y * 3.55,
        Vec3::new(6.1, 0.95, 1.08),
        MaterialKind::Metal,
        ctx.mats.corrugated,
        body_tint * 1.15,
        false,
    );
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        base * Mat4::from_translation(Vec3::new(0.0, 4.58, 0.0))
            * Mat4::from_scale(Vec3::new(6.35, 0.16, 1.32)),
        Vec3::splat(0.5),
    );
    // Cream waist band & window strips
    let band = base
        * Mat4::from_translation(Vec3::new(0.0, 2.45, 0.0))
        * Mat4::from_scale(Vec3::new(12.9, 0.22, 2.42));
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Concrete,
        ctx.mats.pavement,
        band,
        Vec3::new(0.85, 0.78, 0.55),
    );
    for (y, rows) in [(1.90f32, 6), (3.80, 5)] {
        for i in 0..rows {
            let x = -5.4 + (i as f32 + 0.5) * (10.8 / rows as f32);
            for &z in &[-1.16f32, 1.16] {
                let m = base
                    * Mat4::from_translation(Vec3::new(x, y, z))
                    * Mat4::from_scale(Vec3::new(10.8 / rows as f32 * 0.72, 0.78, 0.06));
                ctx.prim_d(
                    ctx.box_cpu,
                    MaterialKind::Glass,
                    ctx.mats.glass,
                    m,
                    Vec3::new(0.42, 0.66, 0.78),
                );
            }
        }
    }
    // Cab ends, headlight, route board and pantograph.
    for &sx in &[-1.0f32, 1.0] {
        let cab = base
            * Mat4::from_translation(Vec3::new(sx * 6.28, 2.9, 0.0))
            * Mat4::from_scale(Vec3::new(0.22, 2.7, 2.1));
        ctx.prim_d(
            ctx.box_cpu,
            MaterialKind::Glass,
            ctx.mats.glass,
            cab,
            Vec3::new(0.32, 0.48, 0.6),
        );
        let lamp = base
            * Mat4::from_translation(Vec3::new(sx * 6.42, 1.55, 0.0))
            * Mat4::from_scale(Vec3::new(0.08, 0.3, 0.9));
        ctx.prim_d(
            ctx.box_cpu,
            MaterialKind::Glass,
            ctx.mats.warm_glow,
            lamp,
            Vec3::new(4.2, 3.2, 1.6),
        );
    }
    let sign = base
        * Mat4::from_translation(Vec3::new(4.2, 3.05, 1.22))
        * Mat4::from_scale(Vec3::new(3.4, 0.52, 0.06));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.neon_market,
        sign,
        Vec3::new(2.8, 2.2, 1.4),
    );
    let mast = base
        * Mat4::from_translation(Vec3::new(0.0, 5.25, 0.0))
        * Mat4::from_scale(Vec3::new(0.10, 1.5, 0.10));
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        mast,
        Vec3::splat(0.45),
    );
    for &sx in &[-0.8f32, 0.8] {
        let arm = base
            * Mat4::from_translation(Vec3::new(sx, 5.95, 0.0))
            * Mat4::from_rotation_z(sx * 0.75)
            * Mat4::from_scale(Vec3::new(0.05, 1.0, 0.05));
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            arm,
            Vec3::splat(0.45),
        );
    }
    ctx.lamp(
        center + Vec3::new(0.0, 2.2, 0.0),
        7.0,
        Vec3::new(1.0, 0.72, 0.36),
        2.6,
    );
}

// ---------------------------------------------------------------------------------------------
// HK FACADE ARCHETYPES — six prototypes replace the old uniform box language.
// ---------------------------------------------------------------------------------------------

/// 1/6 — Colonial stone bank with a round-arched colonnade, cornice, pediment and rooftop lantern.
pub(super) fn colonial_stone_arch_bank(
    ctx: &mut DistrictCtx,
    center_xz: Vec2,
    half_xz: Vec2,
    face: Vec2,
    height: f32,
) {
    let fdir = face.normalize_or_zero();
    let (edge, span) = facade_metrics(half_xz, fdir);
    let yaw = facade_yaw(fdir);
    let stone = Vec3::new(0.80, 0.75, 0.64);
    let front = Vec3::new(
        center_xz.x + fdir.x * (edge + 0.22),
        0.0,
        center_xz.y + fdir.y * (edge + 0.22),
    );
    let base = Mat4::from_translation(front) * rot_y(yaw);

    // v0.2.2: the mass starts at 4.50 m so the ground floor is a real banking
    // hall (Phase 3b furnishes it through the plinth-ring door on the north).
    ctx.solid(
        Vec3::new(center_xz.x, (4.5 + height) * 0.5, center_xz.y),
        Vec3::new(half_xz.x, (height - 4.5) * 0.5, half_xz.y),
        MaterialKind::Concrete,
        ctx.mats.concrete,
        stone,
        true,
    );
    // Rusticated plinth as a ring: north face keeps the entrance bay open and
    // the south face carries the vault-annex doorway.
    let (px0, px1, pz0, pz1) = (
        center_xz.x - half_xz.x - 0.55,
        center_xz.x + half_xz.x + 0.55,
        center_xz.y - half_xz.y - 0.55,
        center_xz.y + half_xz.y + 0.55,
    );
    wall_with_gaps(
        ctx,
        true,
        pz1 - 0.30,
        px0,
        px1,
        0.0,
        4.5,
        &[(center_xz.x - 3.0, center_xz.x + 3.0)],
        0.60,
        ctx.mats.pavement,
        stone * 0.92,
    );
    wall_with_gaps(
        ctx,
        true,
        pz0 + 0.275,
        px0,
        px1,
        0.0,
        4.5,
        &[(center_xz.x - 1.8, center_xz.x + 0.4)],
        0.55,
        ctx.mats.pavement,
        stone * 0.92,
    );
    for &(wx, w0, w1) in &[(px0 + 0.275, pz0, pz1), (px1 - 0.275, pz0, pz1)] {
        ctx.solid(
            Vec3::new(wx, 2.25, (w0 + w1) * 0.5),
            Vec3::new(0.275, 2.25, (w1 - w0) * 0.5),
            MaterialKind::Concrete,
            ctx.mats.pavement,
            stone * 0.92,
            false,
        );
    }
    // Hall floor slab (the plinth ring stays open at ground level).
    // v0.3.1 WS-P0F: interior floor binds the polished terrazzo ground set.
    ctx.solid(
        Vec3::new(center_xz.x, 0.10, center_xz.y),
        Vec3::new(half_xz.x, 0.10, half_xz.y),
        MaterialKind::Concrete,
        ctx.mats.interior_floor,
        stone,
        false,
    );

    let bays = 5usize;
    let bay_w = span * 1.72 / bays as f32;
    let run0 = -span * 0.86;
    for i in 0..=bays {
        let lx = run0 + i as f32 * bay_w;
        let m = base
            * Mat4::from_translation(Vec3::new(lx, 1.0, 0.15))
            * Mat4::from_scale(Vec3::new(0.76, 1.0, 0.76));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Concrete,
            ctx.mats.pavement,
            m,
            stone * 0.9,
        );
        let m = base
            * Mat4::from_translation(Vec3::new(lx, 5.0, 0.15))
            * Mat4::from_scale(Vec3::new(0.44, 7.2, 0.44));
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Concrete,
            ctx.mats.concrete,
            m,
            stone * 1.04,
        );
        let m = base
            * Mat4::from_translation(Vec3::new(lx, 8.82, 0.15))
            * Mat4::from_scale(Vec3::new(0.82, 0.42, 0.82));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Concrete,
            ctx.mats.pavement,
            m,
            stone,
        );
        let up = base
            * Mat4::from_translation(Vec3::new(lx, 0.42, 0.62))
            * Mat4::from_scale(Vec3::new(0.30, 0.30, 0.14));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.warm_glow,
            up,
            Vec3::new(2.0, 1.4, 0.7),
        );
    }
    for b in 0..bays {
        let cx = run0 + (b as f32 + 0.5) * bay_w;
        stone_arch(
            ctx,
            base,
            cx,
            9.03,
            bay_w * 0.38,
            1.05,
            ctx.mats.pavement,
            stone,
        );
        // Warm arch soffit lighting so the colonnade reads at night.
        let arc_r = bay_w * 0.38;
        for k in 0..7 {
            let ang = PI * (k as f32 + 0.5) / 7.0;
            let lx = cx + arc_r * ang.cos();
            let ly = 9.03 + arc_r * ang.sin();
            let m = base
                * Mat4::from_translation(Vec3::new(lx, ly, 0.62))
                * Mat4::from_scale(Vec3::new(0.30, 0.20, 0.12));
            ctx.prim_d(
                ctx.sign_cpu,
                MaterialKind::Glass,
                ctx.mats.warm_glow,
                m,
                Vec3::new(2.4, 1.7, 0.9),
            );
        }
        // Recessed bronze/glass shopfront bays.
        let m = base
            * Mat4::from_translation(Vec3::new(cx, 4.4, -0.18))
            * Mat4::from_scale(Vec3::new(bay_w * 0.62, 5.8, 0.22));
        ctx.prim_d(
            ctx.box_cpu,
            MaterialKind::Glass,
            ctx.mats.glass,
            m,
            Vec3::new(0.26, 0.20, 0.12),
        );
    }

    // Entablature, cornice and balustrade.
    let m = base
        * Mat4::from_translation(Vec3::new(0.0, 10.05, 0.0))
        * Mat4::from_scale(Vec3::new(span * 1.86, 0.85, 1.9));
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Concrete,
        ctx.mats.concrete,
        m,
        stone,
    );
    let m = base
        * Mat4::from_translation(Vec3::new(0.0, 10.72, 0.0))
        * Mat4::from_scale(Vec3::new(span * 1.96, 0.34, 2.2));
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Concrete,
        ctx.mats.pavement,
        m,
        stone * 1.06,
    );
    for i in 0..=(bays * 3) {
        let lx = -span * 0.9 + i as f32 * (span * 1.8 / (bays * 3) as f32);
        let m = base
            * Mat4::from_translation(Vec3::new(lx, 11.05, 0.72))
            * Mat4::from_scale(Vec3::new(0.18, 0.62, 0.18));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Concrete,
            ctx.mats.pavement,
            m,
            stone,
        );
    }

    // Upper storey windows + central pediment.
    glass_panel_grid(
        ctx,
        base,
        -span * 0.78,
        span * 0.78,
        11.6,
        height - 1.8,
        bays * 2,
        3,
        ctx.mats.glass,
        Vec3::new(0.30, 0.34, 0.36),
    );
    let ped_w = span * 0.72;
    for (i, w) in [1.0f32, 0.82, 0.62, 0.40].iter().enumerate() {
        let m = base
            * Mat4::from_translation(Vec3::new(0.0, 11.5 + i as f32 * 0.55, 0.0))
            * Mat4::from_scale(Vec3::new(ped_w * w, 0.28, 1.55 - i as f32 * 0.16));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Concrete,
            ctx.mats.pavement,
            m,
            stone * 1.03,
        );
    }

    // Rooftop stone lantern / clock tower.
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Concrete,
        ctx.mats.pavement,
        base * Mat4::from_translation(Vec3::new(0.0, height + 1.6, -0.6))
            * Mat4::from_scale(Vec3::new(6.2, 3.2, 5.2)),
        stone,
    );
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Concrete,
        ctx.mats.concrete,
        base * Mat4::from_translation(Vec3::new(0.0, height + 3.9, -0.6))
            * Mat4::from_scale(Vec3::new(2.4, 1.8, 2.4)),
        stone * 1.08,
    );
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        base * Mat4::from_translation(Vec3::new(0.0, height + 5.3, -0.6))
            * Mat4::from_scale(Vec3::new(0.10, 2.6, 0.10)),
        Vec3::splat(0.45),
    );

    // Entrance steps with a 16° invisible ramp over the visible treads.
    for i in 0..3 {
        let m =
            base * Mat4::from_translation(Vec3::new(
                0.0,
                0.10 + i as f32 * 0.17,
                2.45 - i as f32 * 0.42,
            )) * Mat4::from_scale(Vec3::new(span * 1.02, 0.18, 0.52));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Concrete,
            ctx.mats.pavement,
            m,
            stone,
        );
    }
    let s = front + Vec3::new(fdir.x, 0.0, fdir.y) * 2.9 + Vec3::Y * 0.02;
    let e = front + Vec3::new(fdir.x, 0.0, fdir.y) * 1.35 + Vec3::Y * 0.52;
    v021_wedges::add_climb_wedge(ctx.physics, s, e, span * 0.95, MaterialKind::Concrete, 0.02);
    ctx.lamp(
        front + Vec3::new(fdir.x, 0.0, fdir.y) * 1.2 + Vec3::Y * 4.2,
        15.0,
        Vec3::new(1.0, 0.72, 0.38),
        3.4,
    );
}

/// 2/6 — Brutalist financial tower: expressed concrete piers, deep reveals, stepped crown.
pub(super) fn brutalist_financial_tower(
    ctx: &mut DistrictCtx,
    center_xz: Vec2,
    half_xz: Vec2,
    face: Vec2,
    height: f32,
    logo_mat: usize,
) {
    let fdir = face.normalize_or_zero();
    let (edge, span) = facade_metrics(half_xz, fdir);
    let yaw = facade_yaw(fdir);
    let conc = Vec3::new(0.72, 0.73, 0.74);
    let front = Vec3::new(
        center_xz.x + fdir.x * (edge + 0.10),
        0.0,
        center_xz.y + fdir.y * (edge + 0.10),
    );
    let base = Mat4::from_translation(front) * rot_y(yaw);
    ctx.solid(
        Vec3::new(center_xz.x, height * 0.5, center_xz.y),
        Vec3::new(half_xz.x, height * 0.5, half_xz.y),
        MaterialKind::Concrete,
        ctx.mats.concrete,
        conc,
        true,
    );
    // Podium + dark recessed lobby.
    ctx.solid(
        Vec3::new(center_xz.x, 3.1, center_xz.y),
        Vec3::new(half_xz.x + 0.55, 3.1, half_xz.y + 0.55),
        MaterialKind::Concrete,
        ctx.mats.concrete,
        conc * 1.04,
        false,
    );
    let m = base
        * Mat4::from_translation(Vec3::new(0.0, 2.2, 0.05))
        * Mat4::from_scale(Vec3::new(span * 1.72, 4.1, 0.28));
    ctx.prim_d(
        ctx.box_cpu,
        MaterialKind::Glass,
        ctx.mats.glass,
        m,
        Vec3::new(0.16, 0.22, 0.28),
    );

    let bays = (span * 2.0 / 2.5).floor().max(3.0) as usize;
    let bay_w = span * 1.82 / bays as f32;
    let shaft_y0 = 6.4f32;
    let shaft_y1 = height - 4.2;
    for b in 0..bays {
        let lx = -span * 0.91 + (b as f32 + 0.5) * bay_w;
        // Deep glazing strip.
        let m = base
            * Mat4::from_translation(Vec3::new(lx, (shaft_y0 + shaft_y1) * 0.5, -0.02))
            * Mat4::from_scale(Vec3::new(bay_w * 0.62, shaft_y1 - shaft_y0, 0.22));
        ctx.prim_d(
            ctx.box_cpu,
            MaterialKind::Glass,
            ctx.mats.glass,
            m,
            Vec3::new(0.18, 0.26, 0.31),
        );
        // Exposed pier.
        let m =
            base * Mat4::from_translation(Vec3::new(
                lx + bay_w * 0.40,
                (shaft_y0 + shaft_y1) * 0.5,
                0.35,
            )) * Mat4::from_scale(Vec3::new(0.46, shaft_y1 - shaft_y0, 0.95));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Concrete,
            ctx.mats.concrete,
            m,
            conc * 1.06,
        );
        // Mid-floor spandrel bands.
        let floors = ((shaft_y1 - shaft_y0) / 3.4).floor().max(1.0) as usize;
        for f in 0..=floors {
            let y = shaft_y0 + f as f32 * 3.4;
            if y > shaft_y1 {
                break;
            }
            let m = base
                * Mat4::from_translation(Vec3::new(lx, y, 0.28))
                * Mat4::from_scale(Vec3::new(bay_w * 0.86, 0.20, 0.62));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Concrete,
                ctx.mats.concrete,
                m,
                conc * 0.98,
            );
        }
    }
    // Crown setbacks + mechanical penthouse + aviation mast.
    let crown_h = 3.6;
    ctx.solid(
        Vec3::new(center_xz.x, height + crown_h * 0.5, center_xz.y),
        Vec3::new(half_xz.x * 0.82, crown_h * 0.5, half_xz.y * 0.82),
        MaterialKind::Concrete,
        ctx.mats.concrete,
        conc * 1.02,
        true,
    );
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        Mat4::from_translation(Vec3::new(center_xz.x, height + crown_h + 0.9, center_xz.y))
            * Mat4::from_scale(Vec3::new(half_xz.x * 1.1, 1.4, half_xz.y * 1.1)),
        Vec3::splat(0.5),
    );
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        Mat4::from_translation(Vec3::new(center_xz.x, height + crown_h + 7.5, center_xz.y))
            * Mat4::from_scale(Vec3::new(0.20, 12.0, 0.20)),
        Vec3::splat(0.45),
    );
    ctx.prim_d(
        ctx.box_cpu,
        MaterialKind::Glass,
        ctx.mats.red_led,
        Mat4::from_translation(Vec3::new(center_xz.x, height + crown_h + 13.6, center_xz.y))
            * Mat4::from_scale(Vec3::new(0.34, 0.34, 0.34)),
        Vec3::new(4.5, 0.6, 0.5),
    );
    // Giant logo band.
    let m = base
        * Mat4::from_translation(Vec3::new(0.0, height - 3.0, 0.55))
        * Mat4::from_scale(Vec3::new(span * 1.1, 2.6, 0.22));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        logo_mat,
        m,
        Vec3::new(2.4, 2.6, 3.0),
    );
    // Lobby canopy + steps.
    let canopy = base
        * Mat4::from_translation(Vec3::new(0.0, 4.7, 1.6))
        * Mat4::from_scale(Vec3::new(span * 0.92, 0.25, 3.0));
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        canopy,
        Vec3::splat(0.48),
    );
    for &sx in &[-span * 0.35, span * 0.35] {
        let post = base
            * Mat4::from_translation(Vec3::new(sx, 2.35, 2.85))
            * Mat4::from_scale(Vec3::new(0.14, 4.7, 0.14));
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            post,
            Vec3::splat(0.5),
        );
    }
    let s = front + Vec3::new(fdir.x, 0.0, fdir.y) * 2.4 + Vec3::Y * 0.02;
    let e = front + Vec3::new(fdir.x, 0.0, fdir.y) * 1.1 + Vec3::Y * 0.44;
    v021_wedges::add_climb_wedge(ctx.physics, s, e, span * 0.8, MaterialKind::Concrete, 0.02);
    ctx.lamp(
        front + Vec3::new(fdir.x, 0.0, fdir.y) * 1.6 + Vec3::Y * 3.6,
        13.0,
        Vec3::new(0.45, 0.85, 1.0),
        3.0,
    );
}

/// 3/6 — Post-war tong lau: narrow shophouse, timber balconies, AC boxes, rooftop tank.
pub(super) fn post_war_tong_lau(
    ctx: &mut DistrictCtx,
    center_xz: Vec2,
    half_xz: Vec2,
    face: Vec2,
    floors: usize,
    neon_mat: usize,
    neon_tint: Vec3,
) {
    let fdir = face.normalize_or_zero();
    let (edge, span) = facade_metrics(half_xz, fdir);
    let yaw = facade_yaw(fdir);
    let floor_h = 3.0;
    let total_h = 4.0 + floors as f32 * floor_h;
    let front = Vec3::new(
        center_xz.x + fdir.x * (edge + 0.08),
        0.0,
        center_xz.y + fdir.y * (edge + 0.08),
    );
    let base = Mat4::from_translation(front) * rot_y(yaw);
    let wall_tint = Vec3::new(0.74, 0.67, 0.58);
    ctx.solid(
        Vec3::new(center_xz.x, total_h * 0.5, center_xz.y),
        Vec3::new(half_xz.x, total_h * 0.5, half_xz.y),
        MaterialKind::Concrete,
        ctx.mats.brick,
        wall_tint,
        true,
    );
    // Ground-floor roller shutter + awning.
    let m = base
        * Mat4::from_translation(Vec3::new(0.0, 1.85, 0.10))
        * Mat4::from_scale(Vec3::new(span * 1.72, 3.5, 0.22));
    ctx.prim_d(
        ctx.box_cpu,
        MaterialKind::Metal,
        ctx.mats.corrugated,
        m,
        Vec3::new(0.38, 0.40, 0.43),
    );
    for i in 0..8 {
        let y = 0.45 + i as f32 * 0.42;
        let slat = base
            * Mat4::from_translation(Vec3::new(0.0, y, 0.23))
            * Mat4::from_scale(Vec3::new(span * 1.6, 0.05, 0.04));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            slat,
            Vec3::splat(0.45),
        );
    }
    let awning = base
        * Mat4::from_translation(Vec3::new(0.0, 3.95, 0.95))
        * Mat4::from_rotation_x(0.20)
        * Mat4::from_scale(Vec3::new(span * 1.86, 0.16, 1.9));
    ctx.prim_d(
        ctx.box_cpu,
        MaterialKind::Metal,
        ctx.mats.corrugated,
        awning,
        Vec3::new(0.46, 0.48, 0.50),
    );

    let bays = (span * 2.0 / 3.4).floor().max(2.0) as usize;
    let bay_w = span * 1.76 / bays as f32;
    for f in 0..floors {
        let fy = 4.9 + f as f32 * floor_h;
        for b in 0..bays {
            let lx = -span * 0.88 + (b as f32 + 0.5) * bay_w;
            // Balcony slab.
            let slab = base
                * Mat4::from_translation(Vec3::new(lx, fy - 1.02, 0.52))
                * Mat4::from_scale(Vec3::new(bay_w * 0.92, 0.18, 1.15));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Concrete,
                ctx.mats.concrete,
                slab,
                wall_tint * 1.04,
            );
            // Window / timber shutters.
            let lit = (f + b) % 3 == 0;
            let m = base
                * Mat4::from_translation(Vec3::new(lx, fy, 0.10))
                * Mat4::from_scale(Vec3::new(bay_w * 0.62, 1.55, 0.16));
            ctx.prim_d(
                ctx.box_cpu,
                MaterialKind::Glass,
                if lit {
                    ctx.mats.warm_glow
                } else {
                    ctx.mats.glass
                },
                m,
                if lit {
                    Vec3::new(1.5, 1.22, 0.9)
                } else {
                    Vec3::new(0.25, 0.34, 0.40)
                },
            );
            // Veranda rail posts + laundry pole.
            for k in 0..5 {
                let rx = lx - bay_w * 0.42 + k as f32 * (bay_w * 0.84 / 4.0);
                let post = base
                    * Mat4::from_translation(Vec3::new(rx, fy - 0.52, 1.06))
                    * Mat4::from_scale(Vec3::new(0.06, 0.92, 0.06));
                ctx.prim_d(
                    ctx.cyl_cpu,
                    MaterialKind::Metal,
                    ctx.mats.dark_steel,
                    post,
                    Vec3::splat(0.5),
                );
            }
            let pole = base
                * Mat4::from_translation(Vec3::new(lx, fy + 0.45, 1.28))
                * Mat4::from_rotation_z(FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(0.035, bay_w * 0.9, 0.035));
            ctx.prim_d(
                ctx.cyl_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                pole,
                Vec3::splat(0.55),
            );
            // AC condenser box.
            if (f + b) % 2 == 0 {
                let ac = base
                    * Mat4::from_translation(Vec3::new(lx + bay_w * 0.28, fy - 0.55, 0.75))
                    * Mat4::from_scale(Vec3::new(0.62, 0.48, 0.52));
                ctx.prim_d(
                    ctx.bevel_cpu,
                    MaterialKind::Metal,
                    ctx.mats.dark_steel,
                    ac,
                    Vec3::new(0.62, 0.63, 0.64),
                );
            }
        }
    }
    // Projecting vertical neon sign.
    let sign_c = front + Vec3::new(fdir.x, 0.0, fdir.y) * 1.15 + Vec3::Y * (total_h * 0.62);
    let m = Mat4::from_translation(sign_c)
        * rot_y(yaw + FRAC_PI_2)
        * Mat4::from_scale(Vec3::new(1.35, total_h * 0.34, 0.18));
    ctx.prim_d(ctx.sign_cpu, MaterialKind::Glass, neon_mat, m, neon_tint);
    // Rooftop water tank, stair hut and antenna.
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Metal,
        ctx.mats.corrugated,
        Mat4::from_translation(Vec3::new(
            center_xz.x + half_xz.x * 0.35,
            total_h + 1.05,
            center_xz.y - half_xz.y * 0.25,
        )) * Mat4::from_scale(Vec3::new(1.15, 2.1, 1.15)),
        Vec3::new(0.55, 0.58, 0.60),
    );
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Concrete,
        ctx.mats.concrete,
        Mat4::from_translation(Vec3::new(
            center_xz.x - half_xz.x * 0.30,
            total_h + 1.15,
            center_xz.y + half_xz.y * 0.30,
        )) * Mat4::from_scale(Vec3::new(2.0, 2.3, 2.0)),
        wall_tint,
    );
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        Mat4::from_translation(Vec3::new(center_xz.x, total_h + 3.8, center_xz.y))
            * Mat4::from_scale(Vec3::new(0.05, 5.0, 0.05)),
        Vec3::splat(0.45),
    );
}

/// 4/6 — Neon network mall / wet-market roller-shutter block.
pub(super) fn neon_wet_market_mall(
    ctx: &mut DistrictCtx,
    center_xz: Vec2,
    half_xz: Vec2,
    face: Vec2,
    height: f32,
    sign_mat: usize,
    // Bay indices left open (no roller shutter / counter) so a playable
    // interior behind the arcade can be entered.  Phase 3b leaves the Des
    // Voeux warehouse loading bay open through this list.
    open_bays: &[usize],
) {
    let fdir = face.normalize_or_zero();
    let (edge, span) = facade_metrics(half_xz, fdir);
    let yaw = facade_yaw(fdir);
    let front = Vec3::new(
        center_xz.x + fdir.x * (edge + 0.12),
        0.0,
        center_xz.y + fdir.y * (edge + 0.12),
    );
    let base = Mat4::from_translation(front) * rot_y(yaw);
    let upper = Vec3::new(0.46, 0.50, 0.54);
    // Upper mass starts above the open market arcade.
    ctx.solid(
        Vec3::new(center_xz.x, height * 0.5 + 2.2, center_xz.y),
        Vec3::new(half_xz.x, height * 0.5 - 2.2, half_xz.y),
        MaterialKind::Concrete,
        ctx.mats.concrete,
        upper,
        true,
    );
    // Ground arcade columns + roller shutters.
    let bays = (span * 2.0 / 4.5).floor().max(2.0) as usize;
    let bay_w = span * 1.8 / bays as f32;
    for i in 0..=bays {
        let lx = -span * 0.9 + i as f32 * bay_w;
        let col = base
            * Mat4::from_translation(Vec3::new(lx, 2.2, 0.15))
            * Mat4::from_scale(Vec3::new(0.42, 4.4, 0.42));
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Concrete,
            ctx.mats.concrete,
            col,
            upper * 1.12,
        );
    }
    for b in 0..bays {
        let lx = -span * 0.9 + (b as f32 + 0.5) * bay_w;
        let sign = base
            * Mat4::from_translation(Vec3::new(lx, 4.35, 0.32))
            * Mat4::from_scale(Vec3::new(bay_w * 0.70, 0.72, 0.14));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            sign_mat,
            sign,
            Vec3::new(2.6, 2.1, 1.5),
        );
        if open_bays.contains(&b) {
            continue;
        }
        let shutter = base
            * Mat4::from_translation(Vec3::new(lx, 2.0, -0.35))
            * Mat4::from_scale(Vec3::new(bay_w * 0.82, 3.8, 0.20));
        ctx.prim_d(
            ctx.box_cpu,
            MaterialKind::Metal,
            ctx.mats.corrugated,
            shutter,
            Vec3::new(0.36, 0.38, 0.41),
        );
        // Steel market counter + crates under the arcade.
        let counter = base
            * Mat4::from_translation(Vec3::new(lx, 0.72, 0.90))
            * Mat4::from_scale(Vec3::new(bay_w * 0.62, 0.92, 1.0));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            counter,
            Vec3::splat(0.62),
        );
        for k in 0..3 {
            let crate_box = base
                * Mat4::from_translation(Vec3::new(lx - bay_w * 0.22 + k as f32 * 0.46, 1.30, 0.9))
                * Mat4::from_rotation_y(k as f32 * 0.3)
                * Mat4::from_scale(Vec3::new(0.42, 0.34, 0.42));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Wood,
                ctx.mats.planks,
                crate_box,
                Vec3::new(0.68, 0.58, 0.42),
            );
        }
    }
    // Upper curtain wall with glowing mullions and stacked neon boards.
    let y0 = 5.2f32;
    let rows = ((height - y0) / 3.4).floor().max(1.0) as usize;
    glass_panel_grid(
        ctx,
        base,
        -span * 0.86,
        span * 0.86,
        y0,
        y0 + rows as f32 * 3.4,
        bays,
        rows,
        ctx.mats.megablock_glass,
        Vec3::new(0.40, 0.58, 0.72),
    );
    for i in 0..=bays {
        let lx = -span * 0.87 + i as f32 * (span * 1.74 / bays as f32);
        let m = base
            * Mat4::from_translation(Vec3::new(lx, y0 + rows as f32 * 1.7, 0.20))
            * Mat4::from_scale(Vec3::new(0.16, rows as f32 * 3.4, 0.32));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Glass,
            ctx.mats.cyan_glow,
            m,
            Vec3::new(0.6, 2.0, 2.6),
        );
    }
    let boards = 3usize;
    for i in 0..boards {
        let lx = -span * 0.55 + i as f32 * span * 0.55;
        let y = y0 + 2.0 + (i % 2) as f32 * 2.4;
        let m = base
            * Mat4::from_translation(Vec3::new(lx, y, 0.55))
            * Mat4::from_scale(Vec3::new(span * 0.42, 1.9, 0.18));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            sign_mat,
            m,
            Vec3::new(2.8, 2.4, 1.7),
        );
    }
    // Roof plant + big neon crown sign.
    for &sx in &[-half_xz.x * 0.45, half_xz.x * 0.45] {
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Metal,
            ctx.mats.corrugated,
            Mat4::from_translation(Vec3::new(center_xz.x + sx, height + 1.15, center_xz.y))
                * Mat4::from_scale(Vec3::new(1.4, 2.3, 1.4)),
            Vec3::new(0.5, 0.54, 0.58),
        );
    }
    let crown = base
        * Mat4::from_translation(Vec3::new(0.0, height + 2.2, 0.0))
        * Mat4::from_scale(Vec3::new(span * 0.92, 3.2, 0.30));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        sign_mat,
        crown,
        Vec3::new(3.0, 2.6, 1.9),
    );
    ctx.lamp(
        front + Vec3::new(fdir.x, 0.0, fdir.y) * 1.0 + Vec3::Y * 3.2,
        14.0,
        Vec3::new(1.0, 0.50, 0.24),
        3.8,
    );
}

/// 5/6 — Glass curtain-wall tower with mullion grid, LED crown and podium lobby.
pub(super) fn glass_curtain_tower(
    ctx: &mut DistrictCtx,
    center_xz: Vec2,
    half_xz: Vec2,
    face: Vec2,
    height: f32,
    crown_mat: usize,
) {
    let fdir = face.normalize_or_zero();
    let (edge, span) = facade_metrics(half_xz, fdir);
    let yaw = facade_yaw(fdir);
    let front = Vec3::new(
        center_xz.x + fdir.x * (edge + 0.10),
        0.0,
        center_xz.y + fdir.y * (edge + 0.10),
    );
    let base = Mat4::from_translation(front) * rot_y(yaw);
    ctx.solid(
        Vec3::new(center_xz.x, height * 0.5, center_xz.y),
        Vec3::new(half_xz.x, height * 0.5, half_xz.y),
        MaterialKind::Concrete,
        ctx.mats.megablock_glass,
        Vec3::new(0.62, 0.78, 0.92),
        true,
    );
    let y0 = 5.0f32;
    // One glass band + spandrel per 3.0 m storey; mullions follow the same
    // 1.6 m bay module so a storey reads as a storey, not a 0.7 m strip.
    let storeys = glass_curtain_wall(
        ctx,
        base,
        -span * 0.88,
        span * 0.88,
        y0,
        (height - 1.2).max(y0 + GLASS_STOREY),
        ctx.mats.megablock_glass,
        Vec3::new(0.55, 0.78, 1.02),
    );
    let glass_h = GLASS_STOREY * storeys as f32;
    let cols = ((span * 1.76) / GLASS_BAY).round().max(3.0) as usize;
    for i in 0..=cols {
        let lx = -span * 0.88 + i as f32 * (span * 1.76 / cols as f32);
        let m = base
            * Mat4::from_translation(Vec3::new(lx, y0 + glass_h * 0.5, 0.18))
            * Mat4::from_scale(Vec3::new(0.10, glass_h, 0.24));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.blue_metal,
            m,
            Vec3::new(0.55, 0.65, 0.78),
        );
    }
    for r in 0..=storeys {
        let y = y0 + r as f32 * GLASS_STOREY;
        let m = base
            * Mat4::from_translation(Vec3::new(0.0, y, 0.17))
            * Mat4::from_scale(Vec3::new(span * 1.78, 0.12, 0.22));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.blue_metal,
            m,
            Vec3::new(0.5, 0.6, 0.72),
        );
    }
    // Podium lobby + set-back crown.
    let m = base
        * Mat4::from_translation(Vec3::new(0.0, 2.2, 0.05))
        * Mat4::from_scale(Vec3::new(span * 1.82, 4.2, 0.25));
    ctx.prim_d(
        ctx.box_cpu,
        MaterialKind::Glass,
        ctx.mats.glass,
        m,
        Vec3::new(0.18, 0.30, 0.40),
    );
    let crown_w = span * 1.86;
    let m = base
        * Mat4::from_translation(Vec3::new(0.0, height + 0.55, 0.0))
        * Mat4::from_scale(Vec3::new(crown_w, 1.1, 1.4));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        crown_mat,
        m,
        Vec3::new(0.4, 1.6, 2.8),
    );
    for &sx in &[-half_xz.x * 0.45, half_xz.x * 0.45] {
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            Mat4::from_translation(Vec3::new(center_xz.x + sx, height + 3.2, center_xz.y))
                * Mat4::from_scale(Vec3::new(0.10, 5.2, 0.10)),
            Vec3::splat(0.45),
        );
    }
    let s = front + Vec3::new(fdir.x, 0.0, fdir.y) * 2.2 + Vec3::Y * 0.02;
    let e = front + Vec3::new(fdir.x, 0.0, fdir.y) * 1.2 + Vec3::Y * 0.30;
    v021_wedges::add_climb_wedge(ctx.physics, s, e, span * 0.7, MaterialKind::Concrete, 0.02);
}

// ---------------------------------------------------------------------------------------------
// DISTRICT A — DES VOEUX ROAD CENTRAL: double tram track, colonial bank colonnade,
// glass towers, wet-market mall and the Star Ferry tunnel portal.
// ---------------------------------------------------------------------------------------------
pub(super) fn build_des_voeux(ctx: &mut DistrictCtx) {
    let road_tint = Vec3::splat(0.9);
    // Roadway extension west from the existing South Cross Avenue.
    for (cz, hz) in [(-12.0f32, 5.0f32)] {
        let _ = cz;
        ctx.destruct(
            Vec3::new(-63.25, 0.016, -12.0),
            Vec3::new(24.75, 0.02, hz),
            MaterialKind::Concrete,
            ctx.mats.road,
            road_tint,
            Vec2::new(6.0, 1.2),
            [5, 1, 2],
            false,
        );
    }
    // North / south pavements.
    ctx.destruct(
        Vec3::new(-67.0, 0.10, -5.6),
        Vec3::new(21.0, 0.10, 1.35),
        MaterialKind::Concrete,
        ctx.mats.pavement,
        Vec3::ONE,
        Vec2::new(8.0, 1.2),
        [2, 1, 2],
        false,
    );
    ctx.destruct(
        Vec3::new(-67.0, 0.10, -18.4),
        Vec3::new(21.0, 0.10, 1.35),
        MaterialKind::Concrete,
        ctx.mats.pavement,
        Vec3::ONE,
        Vec2::new(8.0, 1.2),
        [2, 1, 2],
        false,
    );
    // Zebra crossing where the extension meets the old grid.
    ctx.prim_s(
        ctx.sign_cpu,
        ctx.mats.crosswalk,
        Mat4::from_translation(Vec3::new(-46.0, 0.04, -12.0))
            * rot_y(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(10.2, 0.012, 3.4)),
        Vec3::new(1.5, 1.4, 1.1),
    );

    // Double tram track: two 1.435 m gauge pairs + sleepers + overhead catenary.
    for &track_z in &[-14.8f32, -9.2] {
        for &side in &[-0.7175f32, 0.7175] {
            let m = Mat4::from_translation(Vec3::new(-63.0, 0.055, track_z + side))
                * Mat4::from_scale(Vec3::new(48.0, 0.035, 0.10));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                m,
                Vec3::new(0.72, 0.74, 0.78),
            );
        }
        let mut x = -86.0f32;
        while x < -39.0 {
            let m = Mat4::from_translation(Vec3::new(x, 0.030, track_z))
                * Mat4::from_scale(Vec3::new(0.20, 0.035, 2.35));
            ctx.prim_d(
                ctx.box_cpu,
                MaterialKind::Wood,
                ctx.mats.planks,
                m,
                Vec3::new(0.42, 0.34, 0.28),
            );
            x += 2.6;
        }
    }
    for &px in &[-86.0f32, -74.0, -62.0, -50.0, -40.0] {
        for &side in &[-1.0f32, 1.0] {
            let pz = -12.0 + side * 7.4;
            let pole = Mat4::from_translation(Vec3::new(px, 3.75, pz))
                * Mat4::from_scale(Vec3::new(0.16, 7.5, 0.16));
            ctx.prim_d(
                ctx.cyl_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                pole,
                Vec3::splat(0.48),
            );
            let arm = Mat4::from_translation(Vec3::new(px, 7.25, pz - side * 1.6))
                * Mat4::from_scale(Vec3::new(0.10, 0.10, 3.4));
            ctx.prim_d(
                ctx.bevel_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                arm,
                Vec3::splat(0.46),
            );
        }
    }
    for &track_z in &[-14.8f32, -9.2] {
        let wire = Mat4::from_translation(Vec3::new(-63.0, 6.55, track_z))
            * Mat4::from_rotation_z(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(0.028, 47.0, 0.028));
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            wire,
            Vec3::splat(0.55),
        );
    }

    // Parked double-decker tram on the eastbound track.  The bogies sit
    // `TRAM_BOGIE_Y` above the origin with `TRAM_WHEEL_R` tyres, so the origin
    // must be `rail head - bogie + radius` for the wheels to touch the rail.
    double_decker_tram(ctx, Vec3::new(-74.0, TRAM_PARKED_Y, -9.2), 0.0);

    // Tram stop island with shelter and curb-cut wedges onto both tracks.
    ctx.solid(
        Vec3::new(-62.0, 0.10, -12.0),
        Vec3::new(6.0, 0.10, 0.9),
        MaterialKind::Concrete,
        ctx.mats.pavement,
        Vec3::splat(0.78),
        false,
    );
    for &px in &[-67.4f32, -56.6] {
        for &side in &[-1.0f32, 1.0] {
            let post = Mat4::from_translation(Vec3::new(px, 2.4, -12.0 + side * 0.72))
                * Mat4::from_scale(Vec3::new(0.12, 4.8, 0.12));
            ctx.prim_d(
                ctx.cyl_cpu,
                MaterialKind::Metal,
                ctx.mats.dark_steel,
                post,
                Vec3::splat(0.5),
            );
        }
    }
    let roof = Mat4::from_translation(Vec3::new(-62.0, 4.9, -12.0))
        * Mat4::from_scale(Vec3::new(12.0, 0.18, 2.4));
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        roof,
        Vec3::splat(0.52),
    );
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.warm_glow,
        Mat4::from_translation(Vec3::new(-62.0, 4.72, -12.0))
            * Mat4::from_scale(Vec3::new(11.0, 0.06, 1.4)),
        Vec3::new(2.4, 1.7, 0.9),
    );
    let sign = Mat4::from_translation(Vec3::new(-62.0, 3.0, -12.0))
        * rot_y(FRAC_PI_2)
        * Mat4::from_scale(Vec3::new(2.4, 0.7, 0.12));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.neon_market,
        sign,
        Vec3::new(2.6, 2.2, 1.4),
    );
    for &side in &[-1.0f32, 1.0] {
        v021_wedges::add_curb_wedge(
            ctx.physics,
            Vec3::new(-62.0, 0.02, -12.0 + side * 0.95),
            Vec3::new(0.0, 0.0, -side),
            3.6,
            0.16,
            0.40,
            MaterialKind::Concrete,
        );
    }

    // South-side civic blocks: colonial bank + glass tower + shophouse row.
    colonial_stone_arch_bank(
        ctx,
        Vec2::new(-62.0, -27.0),
        Vec2::new(13.0, 7.0),
        Vec2::Y,
        20.0,
    );
    glass_curtain_tower(
        ctx,
        Vec2::new(-86.0, -27.0),
        Vec2::new(4.5, 6.0),
        Vec2::Y,
        46.0,
        ctx.mats.neon_cyber,
    );
    neon_wet_market_mall(
        ctx,
        Vec2::new(-44.0, -27.0),
        Vec2::new(5.0, 7.0),
        Vec2::Y,
        16.0,
        ctx.mats.neon_market,
        &[1],
    );
    // North-side towers & tenements framing the tram canyon.
    brutalist_financial_tower(
        ctx,
        Vec2::new(-63.0, 12.0),
        Vec2::new(8.0, 8.0),
        -Vec2::Y,
        44.0,
        ctx.mats.sign_billboard_1,
    );
    neon_wet_market_mall(
        ctx,
        Vec2::new(-83.0, 13.0),
        Vec2::new(6.5, 8.0),
        -Vec2::Y,
        17.0,
        ctx.mats.neon_tea,
        &[],
    );
    post_war_tong_lau(
        ctx,
        Vec2::new(-51.0, 10.0),
        Vec2::new(3.4, 8.0),
        -Vec2::Y,
        5,
        ctx.mats.neon_pawn,
        Vec3::new(0.3, 1.0, 0.6) * 2.8,
    );
    post_war_tong_lau(
        ctx,
        Vec2::new(-51.0, 25.5),
        Vec2::new(4.0, 6.5),
        -Vec2::Y,
        4,
        ctx.mats.neon_clinic,
        Vec3::new(1.0, 0.3, 0.7) * 2.6,
    );

    // Boundary walls keeping the expanded district readable and sealed.
    wall_with_gaps(
        ctx,
        true,
        32.0,
        -90.0,
        -38.0,
        0.0,
        7.0,
        &[],
        0.8,
        ctx.mats.concrete,
        Vec3::new(0.55, 0.56, 0.56),
    );
    wall_with_gaps(
        ctx,
        true,
        -38.5,
        -90.0,
        -38.0,
        0.0,
        9.0,
        &[],
        0.8,
        ctx.mats.concrete,
        Vec3::new(0.5, 0.51, 0.52),
    );

    // Star Ferry Pier Tunnel portal at the west end of Des Voeux.
    let portal_x = -91.0f32;
    wall_with_gaps(
        ctx,
        false,
        portal_x,
        -22.0,
        -2.0,
        0.0,
        9.0,
        &[(-14.0, -10.0)],
        1.4,
        ctx.mats.concrete,
        Vec3::new(0.58, 0.56, 0.50),
    );
    let portal_front =
        Mat4::from_translation(Vec3::new(portal_x + 0.7, 0.0, -12.0)) * rot_y(FRAC_PI_2);
    stone_arch(
        ctx,
        portal_front,
        0.0,
        5.2,
        2.6,
        0.9,
        ctx.mats.pavement,
        Vec3::new(0.72, 0.68, 0.58),
    );
    for k in 0..9 {
        let ang = PI * (k as f32 + 0.5) / 9.0;
        let lx = 2.6 * ang.cos();
        let ly = 5.2 + 2.6 * ang.sin();
        let m = portal_front
            * Mat4::from_translation(Vec3::new(lx, ly, 0.62))
            * Mat4::from_scale(Vec3::new(0.46, 0.30, 0.18));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.cyan_glow,
            m,
            Vec3::new(0.9, 3.0, 3.6),
        );
    }
    ctx.prim_d(
        ctx.box_cpu,
        MaterialKind::Glass,
        ctx.mats.glass,
        Mat4::from_translation(Vec3::new(portal_x - 0.8, 2.6, -12.0))
            * Mat4::from_scale(Vec3::new(1.2, 5.2, 4.0)),
        Vec3::new(0.04, 0.05, 0.06),
    );
    // Closed tunnel shutter (solid) behind the portal.
    ctx.solid(
        Vec3::new(portal_x - 0.2, 2.6, -12.0),
        Vec3::new(0.25, 2.6, 2.0),
        MaterialKind::Metal,
        ctx.mats.corrugated,
        Vec3::splat(0.35),
        false,
    );
    let tunnel_sign = Mat4::from_translation(Vec3::new(portal_x + 0.9, 6.9, -12.0))
        * rot_y(FRAC_PI_2)
        * Mat4::from_scale(Vec3::new(6.0, 1.0, 0.16));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.street_nathan,
        tunnel_sign,
        Vec3::new(1.4, 1.4, 1.4),
    );
    for &side in &[-1.0f32, 1.0] {
        let strip = Mat4::from_translation(Vec3::new(portal_x + 1.0, 2.7, -12.0 + side * 2.4))
            * rot_y(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(0.18, 4.8, 0.18));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.cyan_glow,
            strip,
            Vec3::new(0.7, 2.2, 2.8),
        );
    }
    ctx.lamp(
        Vec3::new(portal_x + 3.0, 4.0, -12.0),
        12.0,
        Vec3::new(0.5, 0.75, 1.0),
        3.2,
    );

    // Street furniture / market dressing.
    for &(lx, lz, dir, cyan) in &[
        (-84.0f32, -5.4f32, 1.0f32, true),
        (-50.0, -5.4, 1.0, false),
        (-84.0, -18.6, 1.0, true),
    ] {
        ctx.streetlamp(Vec3::new(lx, 0.2, lz), dir, cyan);
    }
    ctx.lamp(
        Vec3::new(-62.0, 4.2, -27.0),
        18.0,
        Vec3::new(1.0, 0.72, 0.38),
        4.2,
    );
}

// ---------------------------------------------------------------------------------------------
// DISTRICT B — MID-LEVELS: covered escalator, glass-tube skybridges into L2/L3 mall
// interiors and the rooftop helipad extraction anchor.
// ---------------------------------------------------------------------------------------------
pub(super) fn build_midlevels(ctx: &mut DistrictCtx) {
    // Service street linking East Market Avenue to the mall escalator.
    ctx.destruct(
        Vec3::new(41.0, 0.016, -40.0),
        Vec3::new(13.0, 0.02, 4.0),
        MaterialKind::Concrete,
        ctx.mats.asphalt,
        Vec3::ONE,
        Vec2::new(4.0, 1.2),
        [4, 1, 2],
        false,
    );
    ctx.destruct(
        Vec3::new(28.0, 0.017, -39.2),
        Vec3::new(4.4, 0.02, 4.8),
        MaterialKind::Concrete,
        ctx.mats.road,
        Vec3::ONE,
        Vec2::new(1.0, 2.0),
        [2, 1, 2],
        false,
    );
    // Mid-Levels street between the existing east blocks and the new mall.
    ctx.destruct(
        Vec3::new(51.0, 0.016, -25.0),
        Vec3::new(3.0, 0.02, 19.0),
        MaterialKind::Concrete,
        ctx.mats.asphalt,
        Vec3::ONE,
        Vec2::new(1.4, 4.0),
        [2, 1, 4],
        false,
    );
    for &(sx, sz, hx, hz) in &[
        (47.8f32, -25.0f32, 0.35f32, 19.0f32),
        (54.2, -25.0, 0.35, 19.0),
        (41.0, -36.2, 13.0, 0.35),
    ] {
        ctx.destruct(
            Vec3::new(sx, 0.10, sz),
            Vec3::new(hx, 0.10, hz),
            MaterialKind::Concrete,
            ctx.mats.pavement,
            Vec3::ONE,
            Vec2::new(2.0, 3.0),
            [1, 1, 2],
            false,
        );
    }

    let cx = 62.0f32;
    let cz = -24.0f32;
    let hx = 8.0f32;
    let hz = 18.0f32;
    let l1 = 4.72f32;
    let l2 = 10.80f32;
    let l3 = 16.10f32;
    let roof_y = 18.10f32;

    // Ground slab + interior floor rings around a central atrium void.
    // v0.3.1 WS-P0F: mall floors bind the polished terrazzo ground set.
    ctx.solid(
        Vec3::new(cx, 0.10, cz),
        Vec3::new(hx, 0.10, hz),
        MaterialKind::Concrete,
        ctx.mats.interior_floor,
        Vec3::splat(0.80),
        false,
    );
    for level in [l1, l2, l3] {
        let yc = level - 0.16;
        // West / east strips.
        for (sx, shx) in [(cx - hx + 2.0, 2.0), (cx + hx - 2.0, 2.0)] {
            ctx.solid(
                Vec3::new(sx, yc, cz),
                Vec3::new(shx, 0.16, hz),
                MaterialKind::Concrete,
                ctx.mats.interior_floor,
                Vec3::splat(0.74),
                false,
            );
        }
        // North / south strips.
        for (sz, shz) in [(cz - hz + 4.0, 4.0), (cz + hz - 4.0, 4.0)] {
            ctx.solid(
                Vec3::new(cx, yc, sz),
                Vec3::new(hx, 0.16, shz),
                MaterialKind::Concrete,
                ctx.mats.interior_floor,
                Vec3::splat(0.74),
                false,
            );
        }
        // Atrium guardrails.
        for side in [-1.0f32, 1.0] {
            let z0 = cz - 10.0;
            let z1 = cz + 10.0;
            ctx.rail(
                Vec3::new(cx + side * 4.0, level, z0),
                Vec3::new(cx + side * 4.0, level, z1),
            );
            ctx.rail(
                Vec3::new(cx - 4.0, level, cz + side * 10.0),
                Vec3::new(cx + 4.0, level, cz + side * 10.0),
            );
        }
    }

    // Roof with a stair hatch on the east strip, and a plant-room opening at
    // z = -38.6..-32.4 that Phase 3b turns into the sunken relay shack.
    let hatch = (66.5f32, 69.5f32, -11.0f32, -6.0f32);
    for &(bx, bz, bhx, bhz) in &[
        (60.25f32, cz, 6.25f32, hz),
        (69.75, cz, 0.25, hz),
        (68.0, -40.3, 1.5, 1.7),
        (68.0, -21.7, 1.5, 10.7),
    ] {
        ctx.solid(
            Vec3::new(bx, roof_y - 0.14, bz),
            Vec3::new(bhx, 0.14, bhz),
            MaterialKind::Concrete,
            ctx.mats.concrete,
            Vec3::splat(0.70),
            true,
        );
    }
    let _ = hatch;

    // Perimeter walls: solid mullion walls with glass overlays, openings at entrances/bridges.
    let wall_mat = Vec3::new(0.34, 0.38, 0.42);
    // West face (x = 54) — ground entrance, escalator/bridge opening at L2, L3 bridge.
    wall_with_gaps(
        ctx,
        false,
        cx - hx,
        cz - hz,
        cz + hz,
        0.0,
        l1,
        &[(cz - 4.0, cz + 4.0)],
        0.30,
        ctx.mats.dark_steel,
        wall_mat,
    );
    wall_with_gaps(
        ctx,
        false,
        cx - hx,
        cz - hz,
        cz + hz,
        l1,
        l2,
        &[(-19.0, -9.5)],
        0.30,
        ctx.mats.dark_steel,
        wall_mat,
    );
    wall_with_gaps(
        ctx,
        false,
        cx - hx,
        cz - hz,
        cz + hz,
        l2,
        l2 + 3.4,
        &[(-19.0, -9.5)],
        0.30,
        ctx.mats.dark_steel,
        wall_mat,
    );
    wall_with_gaps(
        ctx,
        false,
        cx - hx,
        cz - hz,
        cz + hz,
        l2 + 3.4,
        l3,
        &[],
        0.30,
        ctx.mats.dark_steel,
        wall_mat,
    );
    wall_with_gaps(
        ctx,
        false,
        cx - hx,
        cz - hz,
        cz + hz,
        l3,
        roof_y,
        &[(cz - 5.0, cz)],
        0.30,
        ctx.mats.dark_steel,
        wall_mat,
    );
    // East face (x = 70), north (z = -6) and south (z = -42) faces.
    for &(along_x, fixed, r0, r1) in &[
        (false, cx + hx, cz - hz, cz + hz),
        (true, cz + hz, cx - hx, cx + hx),
        (true, cz - hz, cx - hx, cx + hx),
    ] {
        wall_with_gaps(
            ctx,
            along_x,
            fixed,
            r0,
            r1,
            0.0,
            roof_y,
            &[],
            0.30,
            ctx.mats.dark_steel,
            wall_mat,
        );
    }

    // Curtain-wall glass on the west and south faces.  Retail floors are 4.5 m
    // apart, so each band is one glazed panel whose UVs still put the windows on
    // the 1.6 x 2.6 m module with a per-level lit-window phase.
    let west_base = Mat4::from_translation(Vec3::new(cx - hx - 0.18, 0.0, cz)) * rot_y(FRAC_PI_2);
    glass_band(
        ctx,
        west_base,
        -hz * 0.95,
        hz * 0.95,
        l1 + 0.2,
        l2 - 0.2,
        0.00,
        ctx.mats.megablock_glass,
        Vec3::new(0.52, 0.78, 1.0),
    );
    glass_band(
        ctx,
        west_base,
        -hz * 0.95,
        hz * 0.95,
        l2 + 3.6,
        l3 - 0.2,
        0.36,
        ctx.mats.megablock_glass,
        Vec3::new(0.52, 0.78, 1.0),
    );
    glass_band(
        ctx,
        west_base,
        -hz * 0.95,
        hz * 0.95,
        l3 + 0.2,
        roof_y - 0.3,
        0.71,
        ctx.mats.megablock_glass,
        Vec3::new(0.52, 0.78, 1.0),
    );
    let south_base = Mat4::from_translation(Vec3::new(cx, 0.0, cz - hz - 0.18));
    glass_band(
        ctx,
        south_base,
        -hx * 0.92,
        hx * 0.92,
        l1 + 0.2,
        roof_y - 0.3,
        0.18,
        ctx.mats.megablock_glass,
        Vec3::new(0.46, 0.72, 0.96),
    );
    // Neon crown boards.
    for &(bx, bz, yaw) in &[(cx, cz - hz - 0.4, 0.0f32), (cx - hx - 0.4, cz, FRAC_PI_2)] {
        let base = Mat4::from_translation(Vec3::new(bx, l2 + 3.2, bz)) * rot_y(yaw);
        for i in 0..3 {
            let m = base
                * Mat4::from_translation(Vec3::new(-5.0 + i as f32 * 5.0, 0.0, 0.0))
                * Mat4::from_scale(Vec3::new(4.4, 2.4, 0.22));
            ctx.prim_d(
                ctx.sign_cpu,
                MaterialKind::Glass,
                ctx.mats.neon_cyber,
                m,
                Vec3::new(2.6, 2.8, 3.0),
            );
        }
    }
    // Ground-floor roller-shutter market arcade along the west face.
    for i in 0..5 {
        let z = cz - 13.0 + i as f32 * 5.4;
        if (cz - 4.0..=cz + 4.0).contains(&z) {
            continue;
        }
        let m = Mat4::from_translation(Vec3::new(cx - hx - 0.22, 2.0, z))
            * rot_y(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(4.8, 3.8, 0.22));
        ctx.prim_d(
            ctx.box_cpu,
            MaterialKind::Metal,
            ctx.mats.corrugated,
            m,
            Vec3::new(0.38, 0.40, 0.43),
        );
        let sign = Mat4::from_translation(Vec3::new(cx - hx - 0.45, 4.3, z))
            * rot_y(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(4.0, 0.66, 0.14));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.neon_market,
            sign,
            Vec3::new(2.6, 2.0, 1.4),
        );
    }
    // Columns.
    for &px in &[cx - 6.0f32, cx, cx + 6.0] {
        for &pz in &[cz - 14.0f32, cz, cz + 14.0] {
            ctx.solid(
                Vec3::new(px, roof_y * 0.5, pz),
                Vec3::new(0.34, roof_y * 0.5, 0.34),
                MaterialKind::Concrete,
                ctx.mats.concrete,
                Vec3::splat(0.66),
                false,
            );
        }
    }

    // Covered escalator from street level to the L2 mall interior.
    covered_escalator(
        ctx,
        Vec3::new(49.0, 0.20, -36.0),
        Vec3::new(55.4, l2, -12.0),
        2.2,
        true,
        "Mid-Levels covered escalator",
    );
    // Internal escalators: L2 -> L3 and L2 -> L1 mezzanine.
    covered_escalator(
        ctx,
        Vec3::new(cx - 2.0, l2, cz + 8.5),
        Vec3::new(cx - 2.0, l3, cz - 9.5),
        1.8,
        false,
        "Mall L2->L3 escalator",
    );
    covered_escalator(
        ctx,
        Vec3::new(cx + 2.0, l2, cz + 8.0),
        Vec3::new(cx + 2.0, l1, cz - 1.5),
        1.8,
        false,
        "Mall L2->L1 escalator",
    );
    ctx.solid(
        Vec3::new(cx - 2.0, l2 - 0.14, cz + 8.9),
        Vec3::new(1.2, 0.14, 0.9),
        MaterialKind::Concrete,
        ctx.mats.interior_floor,
        Vec3::splat(0.75),
        false,
    );
    ctx.solid(
        Vec3::new(cx - 2.0, l3 - 0.14, cz - 9.9),
        Vec3::new(1.2, 0.14, 0.9),
        MaterialKind::Concrete,
        ctx.mats.interior_floor,
        Vec3::splat(0.75),
        false,
    );
    // Landings for the internal L2 -> L1 escalator.
    ctx.solid(
        Vec3::new(cx + 2.0, l2 - 0.14, cz + 8.2),
        Vec3::new(1.2, 0.14, 1.2),
        MaterialKind::Concrete,
        ctx.mats.interior_floor,
        Vec3::splat(0.75),
        false,
    );
    ctx.solid(
        Vec3::new(cx + 2.0, l1 - 0.14, cz - 1.5),
        Vec3::new(1.2, 0.14, 1.2),
        MaterialKind::Concrete,
        ctx.mats.interior_floor,
        Vec3::splat(0.75),
        false,
    );

    // L2 skybridge from the expressway deck and L3 skybridge from the warehouse roof.
    steel_glass_skybridge(
        ctx,
        Vec3::new(47.6, l2, -12.0),
        Vec3::new(54.0, l2, -12.0),
        3.4,
        3.0,
    );
    steel_glass_skybridge(
        ctx,
        Vec3::new(46.6, l3, -26.5),
        Vec3::new(54.0, l3, -26.5),
        3.0,
        3.0,
    );

    // L3 -> roof stair through the hatch.
    ctx.stair(
        Vec3::new(68.0, l3, -10.0),
        Vec3::new(68.0, roof_y, -7.2),
        1.5,
        9,
    );
    ctx.rail(Vec3::new(66.95, l3, -10.2), Vec3::new(66.95, roof_y, -7.2));
    ctx.rail(Vec3::new(69.05, l3, -10.2), Vec3::new(69.05, roof_y, -7.2));
    ctx.solid(
        Vec3::new(68.0, roof_y - 0.12, -6.7),
        Vec3::new(1.6, 0.12, 0.7),
        MaterialKind::Concrete,
        ctx.mats.pavement,
        Vec3::splat(0.75),
        false,
    );

    // Rooftop helipad extraction pad.
    let heli = anchors::EXTRACTION_ANCHORS[0].pos;
    ctx.solid(
        Vec3::new(heli.x, roof_y + 0.10, heli.z),
        Vec3::new(5.5, 0.10, 5.5),
        MaterialKind::Concrete,
        ctx.mats.asphalt,
        Vec3::splat(0.55),
        false,
    );
    for (w, h, ox, oz) in [(11.0f32, 0.22f32, 0.0f32, 0.0f32), (0.22, 11.0, 0.0, 0.0)] {
        let m = Mat4::from_translation(Vec3::new(heli.x + ox, roof_y + 0.22, heli.z + oz))
            * Mat4::from_scale(Vec3::new(w, 0.04, h));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.warm_glow,
            m,
            Vec3::new(3.6, 2.8, 1.2),
        );
    }
    for (ox, oz, sx, sz) in [
        (-1.6f32, 0.0f32, 0.42f32, 3.2f32),
        (1.6, 0.0, 0.42, 3.2),
        (0.0, 0.0, 2.8, 0.42),
    ] {
        let m = Mat4::from_translation(Vec3::new(heli.x + ox, roof_y + 0.23, heli.z + oz))
            * Mat4::from_scale(Vec3::new(sx, 0.04, sz));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.warm_glow,
            m,
            Vec3::new(4.2, 3.6, 2.0),
        );
    }
    // Parapet + windsock + fuel drums.
    for &(px, pz, hx2, hz2) in &[
        (cx, cz - hz + 0.16, hx, 0.16f32),
        (cx, cz + hz - 0.16, hx, 0.16),
        (cx - hx + 0.16, cz, 0.16, hz),
        (cx + hx - 0.16, cz, 0.16, hz),
    ] {
        ctx.solid(
            Vec3::new(px, roof_y + 0.45, pz),
            Vec3::new(hx2, 0.45, hz2),
            MaterialKind::Concrete,
            ctx.mats.concrete,
            Vec3::splat(0.6),
            false,
        );
    }
    let sock = Mat4::from_translation(Vec3::new(67.6, roof_y + 2.0, -19.0))
        * Mat4::from_scale(Vec3::new(0.08, 4.0, 0.08));
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        sock,
        Vec3::splat(0.5),
    );
    let sock_cone = Mat4::from_translation(Vec3::new(67.6, roof_y + 3.9, -19.7))
        * Mat4::from_rotation_x(FRAC_PI_2)
        * Mat4::from_scale(Vec3::new(0.45, 0.8, 0.45));
    ctx.prim_d(
        ctx.cyl_cpu,
        MaterialKind::Glass,
        ctx.mats.red_led,
        sock_cone,
        Vec3::new(4.4, 0.7, 0.5),
    );
    for &(dx, dz) in &[(66.0f32, -28.0f32), (64.8, -28.8), (66.8, -29.0)] {
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Metal,
            ctx.mats.corrugated,
            Mat4::from_translation(Vec3::new(dx, roof_y + 0.45, dz))
                * Mat4::from_scale(Vec3::new(0.42, 0.9, 0.42)),
            Vec3::new(0.6, 0.42, 0.22),
        );
    }

    // Boundary gates at both ends of the new service street.
    wall_with_gaps(
        ctx,
        true,
        -6.0,
        47.6,
        54.4,
        0.0,
        4.0,
        &[],
        0.5,
        ctx.mats.dark_steel,
        Vec3::new(0.45, 0.47, 0.5),
    );
    wall_with_gaps(
        ctx,
        true,
        -44.2,
        47.6,
        54.4,
        0.0,
        4.0,
        &[],
        0.5,
        ctx.mats.dark_steel,
        Vec3::new(0.45, 0.47, 0.5),
    );
    wall_with_gaps(
        ctx,
        true,
        -45.0,
        23.4,
        32.6,
        0.0,
        4.0,
        &[],
        0.5,
        ctx.mats.dark_steel,
        Vec3::new(0.45, 0.47, 0.5),
    );

    ctx.indoor(Aabb {
        min: Vec3::new(cx - hx, 0.0, cz - hz),
        max: Vec3::new(cx + hx, roof_y, cz + hz),
    });
    ctx.lamp(
        Vec3::new(cx, l2 + 2.2, cz - 6.0),
        14.0,
        Vec3::new(1.0, 0.62, 0.30),
        3.6,
    );
    ctx.lamp(
        Vec3::new(cx, l3 + 2.0, cz + 4.0),
        13.0,
        Vec3::new(0.35, 0.80, 1.0),
        3.2,
    );
    ctx.lamp(
        Vec3::new(50.0, 6.0, -24.0),
        10.0,
        Vec3::new(0.4, 0.78, 1.0),
        2.6,
    );
    ctx.lamp(
        Vec3::new(heli.x, roof_y + 1.5, heli.z),
        16.0,
        Vec3::new(1.0, 0.25, 0.35),
        4.0,
    );
}

// ---------------------------------------------------------------------------------------------
// DISTRICT C — QUEEN'S ROAD -> LAN KWAI FONG: steep granite stair alley, neon bars,
// wet-market stalls, narrow flank stair and the MTR emergency exit.
// ---------------------------------------------------------------------------------------------
pub(super) fn build_queens_road_lkf(ctx: &mut DistrictCtx) {
    // Queen's Road extension south from the old Central boulevard.
    ctx.destruct(
        Vec3::new(0.0, 0.016, -66.0),
        Vec3::new(7.2, 0.02, 22.0),
        MaterialKind::Concrete,
        ctx.mats.road,
        Vec3::ONE,
        Vec2::new(1.2, 4.0),
        [2, 1, 4],
        false,
    );
    for &sx in &[-8.4f32, 8.4] {
        ctx.destruct(
            Vec3::new(sx, 0.10, -66.0),
            Vec3::new(1.2, 0.10, 22.0),
            MaterialKind::Concrete,
            ctx.mats.pavement,
            Vec3::ONE,
            Vec2::new(2.4, 6.0),
            [1, 1, 4],
            false,
        );
    }
    // Queen's Road cross street at z = -72.
    ctx.destruct(
        Vec3::new(0.0, 0.017, -72.0),
        Vec3::new(36.0, 0.02, 5.0),
        MaterialKind::Concrete,
        ctx.mats.asphalt,
        Vec3::ONE,
        Vec2::new(6.0, 1.0),
        [5, 1, 2],
        false,
    );
    for &(sz, hz) in &[(-66.7f32, 0.8f32), (-77.3, 0.8)] {
        ctx.destruct(
            Vec3::new(0.0, 0.10, sz),
            Vec3::new(36.0, 0.10, hz),
            MaterialKind::Concrete,
            ctx.mats.pavement,
            Vec3::ONE,
            Vec2::new(8.0, 1.0),
            [3, 1, 1],
            false,
        );
    }
    ctx.prim_s(
        ctx.sign_cpu,
        ctx.mats.crosswalk,
        Mat4::from_translation(Vec3::new(0.0, 0.04, -50.0))
            * Mat4::from_scale(Vec3::new(13.6, 0.012, 3.2)),
        Vec3::new(1.5, 1.4, 1.1),
    );

    // Queen's Road blocks (west side / east side).
    brutalist_financial_tower(
        ctx,
        Vec2::new(-17.0, -51.0),
        Vec2::new(7.0, 4.5),
        Vec2::X,
        38.0,
        ctx.mats.sign_billboard_2,
    );
    glass_curtain_tower(
        ctx,
        Vec2::new(-17.0, -61.5),
        Vec2::new(7.0, 4.0),
        Vec2::X,
        42.0,
        ctx.mats.neon_cyber,
    );
    neon_wet_market_mall(
        ctx,
        Vec2::new(-18.0, -84.0),
        Vec2::new(8.0, 6.0),
        Vec2::X,
        16.0,
        ctx.mats.neon_market,
        &[],
    );
    post_war_tong_lau(
        ctx,
        Vec2::new(16.5, -50.5),
        Vec2::new(6.0, 4.5),
        -Vec2::X,
        5,
        ctx.mats.neon_tea,
        Vec3::new(1.0, 0.72, 0.22) * 2.8,
    );
    post_war_tong_lau(
        ctx,
        Vec2::new(16.5, -61.0),
        Vec2::new(6.0, 4.0),
        -Vec2::X,
        4,
        ctx.mats.neon_pawn,
        Vec3::new(0.25, 1.0, 0.55) * 2.7,
    );

    // Lan Kwai Fong lane: flat at the bottom, stairs climbing south.
    ctx.destruct(
        Vec3::new(20.75, 0.10, -82.0),
        Vec3::new(13.25, 0.10, 4.0),
        MaterialKind::Concrete,
        ctx.mats.pavement,
        Vec3::new(0.86, 0.84, 0.82),
        Vec2::new(6.0, 2.0),
        [4, 1, 2],
        false,
    );
    // North retaining wall of the lane with neon shopfronts.  The Neon Dragon
    // frontage occupies x = 9.2..16, so the wall opens there for the den door
    // (Phase 3b) and its two backing signs are skipped.
    wall_with_gaps(
        ctx,
        true,
        -78.0,
        8.0,
        34.0,
        0.0,
        3.4,
        &[(9.2, 16.0)],
        0.8,
        ctx.mats.concrete,
        Vec3::new(0.52, 0.52, 0.50),
    );
    for i in 0..6 {
        let x = 10.0 + i as f32 * 4.0;
        if (9.0..15.0).contains(&x) {
            continue;
        }
        let sign = Mat4::from_translation(Vec3::new(x, 3.1, -78.5))
            * Mat4::from_scale(Vec3::new(2.6, 1.4, 0.16));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.neon_market,
            sign,
            Vec3::new(2.6, 1.8, 1.4),
        );
    }
    // Lane south frontage with the two stair openings.
    wall_with_gaps(
        ctx,
        true,
        -86.0,
        8.0,
        34.0,
        0.0,
        5.0,
        &[(21.8, 30.2), (31.3, 33.1)],
        0.8,
        ctx.mats.brick,
        Vec3::new(0.52, 0.44, 0.40),
    );
    // Bar shells behind the lane frontage west of the main stair.
    for &(bx, hx2, sign_mat) in &[
        (10.5f32, 2.5f32, ctx.mats.neon_tea),
        (15.5, 2.6, ctx.mats.neon_cyber),
        (19.2, 1.8, ctx.mats.neon_pawn),
    ] {
        ctx.solid(
            Vec3::new(bx, 2.5, -91.0),
            Vec3::new(hx2, 2.5, 4.0),
            MaterialKind::Concrete,
            ctx.mats.brick,
            Vec3::new(0.48, 0.40, 0.38),
            false,
        );
        let sign = Mat4::from_translation(Vec3::new(bx, 3.9, -86.7))
            * Mat4::from_scale(Vec3::new(2.8, 1.3, 0.18));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            sign_mat,
            sign,
            Vec3::new(2.8, 2.0, 1.6),
        );
    }

    // Granite stair alley (Ladder Street / Pottinger Street reference).
    let stair_start = Vec3::new(26.0, 0.20, -86.0);
    let stair_end = Vec3::new(26.0, 6.20, -96.0);
    add_stair_flight(
        ctx.physics,
        ctx.batcher,
        ctx.box_cpu,
        MaterialKind::Concrete,
        ctx.mats.pavement,
        stair_start,
        stair_end,
        8.0,
        30,
    );
    ctx.rail(Vec3::new(22.15, 0.2, -86.0), Vec3::new(22.15, 6.2, -96.0));
    ctx.rail(Vec3::new(29.85, 0.2, -86.0), Vec3::new(29.85, 6.2, -96.0));
    // Central divided handrail (two narrow lanes).
    ctx.rail(Vec3::new(26.0, 0.2, -86.0), Vec3::new(26.0, 6.2, -96.0));
    // Narrow flank stair behind the east wall.
    add_stair_flight(
        ctx.physics,
        ctx.batcher,
        ctx.bevel_cpu,
        MaterialKind::Concrete,
        ctx.mats.pavement,
        Vec3::new(32.2, 0.20, -86.0),
        Vec3::new(32.2, 6.20, -96.0),
        1.5,
        30,
    );
    ctx.rail(Vec3::new(31.35, 0.2, -86.0), Vec3::new(31.35, 6.2, -96.2));
    ctx.rail(Vec3::new(33.05, 0.2, -86.0), Vec3::new(33.05, 6.2, -96.2));
    // Alley walls / bar shells on both sides.
    for &wx in &[21.4f32, 30.6, 33.6] {
        ctx.solid(
            Vec3::new(wx, 5.0, -91.0),
            Vec3::new(0.55, 5.0, 5.4),
            MaterialKind::Concrete,
            ctx.mats.brick,
            Vec3::new(0.55, 0.44, 0.40),
            false,
        );
    }
    // Neon bar fronts along the stair walls.
    for i in 0..3 {
        let z = -87.2 - i as f32 * 3.2;
        for &(wx, flip) in &[(21.6f32, 1.0f32), (30.4, -1.0)] {
            let sign =
                Mat4::from_translation(Vec3::new(wx + flip * 0.28, 4.2 - i as f32 * 0.45, z))
                    * rot_y(if flip > 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 })
                    * Mat4::from_scale(Vec3::new(2.4, 2.0, 0.16));
            ctx.prim_d(
                ctx.sign_cpu,
                MaterialKind::Glass,
                if i % 2 == 0 {
                    ctx.mats.neon_tea
                } else {
                    ctx.mats.neon_cyber
                },
                sign,
                Vec3::new(2.8, 2.2, 2.0),
            );
        }
    }
    // Wet-market stalls on the lower landings.
    for &(sx, sz, yaw) in &[(23.4f32, -87.6f32, FRAC_PI_2), (28.6, -88.2, -FRAC_PI_2)] {
        let base = Mat4::from_translation(Vec3::new(sx, 0.55, sz)) * rot_y(yaw);
        let counter = base * Mat4::from_scale(Vec3::new(2.0, 0.9, 1.1));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            counter,
            Vec3::splat(0.62),
        );
        let awning = base
            * Mat4::from_translation(Vec3::new(0.0, 1.45, 0.0))
            * Mat4::from_rotation_x(0.16)
            * Mat4::from_scale(Vec3::new(2.4, 0.10, 1.6));
        ctx.prim_d(
            ctx.box_cpu,
            MaterialKind::Metal,
            ctx.mats.corrugated,
            awning,
            Vec3::new(0.7, 0.36, 0.30),
        );
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Glass,
            ctx.mats.warm_glow,
            base * Mat4::from_translation(Vec3::new(0.0, 1.15, 0.0))
                * Mat4::from_rotation_z(FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(0.05, 1.8, 0.05)),
            Vec3::new(4.0, 2.6, 1.2),
        );
    }

    // Terrace retaining wall with stair openings.
    wall_with_gaps(
        ctx,
        true,
        -96.0,
        10.0,
        38.0,
        0.0,
        6.2,
        &[(21.8, 30.2), (31.3, 33.1)],
        0.9,
        ctx.mats.pavement,
        Vec3::new(0.60, 0.58, 0.54),
    );
    // Raised Lan Kwai Fong terrace deck.
    ctx.solid(
        Vec3::new(24.0, 6.05, -103.0),
        Vec3::new(14.0, 0.15, 7.0),
        MaterialKind::Concrete,
        ctx.mats.pavement,
        Vec3::splat(0.82),
        false,
    );
    // Terrace edge retaining walls + railings.
    for &(px, pz, hx2, hz2) in &[
        (10.0f32, -103.0f32, 0.5f32, 7.0f32),
        (38.0, -103.0, 0.5, 7.0),
        (24.0, -110.0, 14.0, 0.5),
    ] {
        ctx.solid(
            Vec3::new(px, 3.1, pz),
            Vec3::new(hx2, 3.1, hz2),
            MaterialKind::Concrete,
            ctx.mats.pavement,
            Vec3::new(0.55, 0.53, 0.50),
            false,
        );
    }
    for &(x0, x1) in &[(10.0f32, 21.8f32), (30.2, 31.3), (33.1, 38.0)] {
        ctx.rail(Vec3::new(x0, 6.2, -96.2), Vec3::new(x1, 6.2, -96.2));
    }
    // Bars around the terrace.
    for &(bx, bz, hx2, hz2, yaw, sign_mat) in &[
        (
            24.0f32,
            -107.0f32,
            10.0f32,
            3.0f32,
            0.0f32,
            ctx.mats.neon_tea,
        ),
        (34.0, -103.0, 3.0, 5.0, -FRAC_PI_2, ctx.mats.neon_pawn),
        (14.0, -103.0, 3.0, 5.0, FRAC_PI_2, ctx.mats.neon_clinic),
    ] {
        ctx.solid(
            Vec3::new(bx, 9.2, bz),
            Vec3::new(hx2, 3.0, hz2),
            MaterialKind::Concrete,
            ctx.mats.brick,
            Vec3::new(0.48, 0.40, 0.38),
            false,
        );
        let front = if yaw == 0.0 {
            Vec3::new(bx, 7.0, bz + hz2 + 0.12)
        } else {
            Vec3::new(bx - yaw.signum() * (hx2 + 0.12), 7.0, bz)
        };
        let sign =
            Mat4::from_translation(front) * rot_y(yaw) * Mat4::from_scale(Vec3::new(6.0, 2.4, 0.2));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            sign_mat,
            sign,
            Vec3::new(2.8, 2.2, 1.8),
        );
        // Warm doorway.
        let door = Mat4::from_translation(front - Vec3::Y * 3.0)
            * rot_y(yaw)
            * Mat4::from_scale(Vec3::new(1.8, 2.8, 0.16));
        ctx.prim_d(
            ctx.box_cpu,
            MaterialKind::Glass,
            ctx.mats.warm_glow,
            door,
            Vec3::new(1.8, 1.3, 0.7),
        );
    }
    // Terrace tables, umbrellas and lanterns.
    for &(tx, tz) in &[(20.0f32, -100.5f32), (27.0, -99.5), (31.0, -101.5)] {
        let base = Mat4::from_translation(Vec3::new(tx, 6.2, tz));
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Metal,
            ctx.mats.dark_steel,
            base * Mat4::from_translation(Vec3::Y * 0.38)
                * Mat4::from_scale(Vec3::new(0.55, 0.76, 0.55)),
            Vec3::splat(0.55),
        );
        ctx.prim_d(
            ctx.cyl_cpu,
            MaterialKind::Wood,
            ctx.mats.planks,
            base * Mat4::from_translation(Vec3::Y * 0.78)
                * Mat4::from_scale(Vec3::new(1.0, 0.08, 1.0)),
            Vec3::new(0.75, 0.62, 0.44),
        );
        ctx.prim_d(
            ctx.canopy_cpu,
            MaterialKind::Wood,
            ctx.mats.red_led,
            base * Mat4::from_translation(Vec3::Y * 2.35)
                * Mat4::from_scale(Vec3::new(2.3, 0.55, 2.3)),
            Vec3::new(1.3, 0.8, 0.75),
        );
    }

    // MTR Emergency Exit kiosk on the lane (anchor sits on the pavement in front).
    let mtr = anchors::EXTRACTION_ANCHORS[2].pos;
    let kiosk_z = mtr.z - 2.0;
    ctx.solid(
        Vec3::new(mtr.x, 1.7, kiosk_z),
        Vec3::new(1.7, 1.7, 1.2),
        MaterialKind::Concrete,
        ctx.mats.pavement,
        Vec3::new(0.20, 0.56, 0.34),
        false,
    );
    for &sx in &[-1.62f32, 1.62] {
        for &sz in &[-1.12f32, 1.12] {
            let strip = Mat4::from_translation(Vec3::new(mtr.x + sx, 1.6, kiosk_z + sz))
                * Mat4::from_scale(Vec3::new(0.08, 3.0, 0.08));
            ctx.prim_d(
                ctx.sign_cpu,
                MaterialKind::Glass,
                ctx.mats.neon_clinic,
                strip,
                Vec3::new(1.0, 2.4, 1.2),
            );
        }
    }
    // Bright MTR-green fascia facing the lane.
    let fascia = Mat4::from_translation(Vec3::new(mtr.x, 3.35, kiosk_z + 1.30))
        * Mat4::from_scale(Vec3::new(3.0, 0.62, 0.12));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.neon_clinic,
        fascia,
        Vec3::new(0.75, 2.7, 1.25),
    );
    // Four-sided rooftop MTR totem so the exit reads from the whole lane.
    let totem = Mat4::from_translation(Vec3::new(mtr.x, 4.45, kiosk_z))
        * Mat4::from_scale(Vec3::new(1.5, 1.25, 1.05));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.neon_clinic,
        totem,
        Vec3::new(0.85, 2.8, 1.35),
    );
    let canopy = Mat4::from_translation(Vec3::new(mtr.x, 3.62, kiosk_z + 1.55))
        * Mat4::from_scale(Vec3::new(4.0, 0.12, 1.2));
    ctx.prim_d(
        ctx.bevel_cpu,
        MaterialKind::Metal,
        ctx.mats.dark_steel,
        canopy,
        Vec3::splat(0.5),
    );
    for &sx in &[-1.25f32, 1.25] {
        let strip = Mat4::from_translation(Vec3::new(mtr.x + sx, 2.55, kiosk_z + 1.28))
            * Mat4::from_scale(Vec3::new(0.10, 1.5, 0.10));
        ctx.prim_d(
            ctx.sign_cpu,
            MaterialKind::Glass,
            ctx.mats.warm_glow,
            strip,
            Vec3::new(1.6, 1.3, 0.8),
        );
    }
    ctx.prim_d(
        ctx.box_cpu,
        MaterialKind::Glass,
        ctx.mats.warm_glow,
        Mat4::from_translation(Vec3::new(mtr.x, 1.5, kiosk_z + 1.22))
            * Mat4::from_scale(Vec3::new(2.4, 0.42, 0.08)),
        Vec3::new(2.2, 1.8, 0.5),
    );
    let mtr_sign = Mat4::from_translation(Vec3::new(mtr.x, 3.7, kiosk_z + 1.24))
        * Mat4::from_scale(Vec3::new(3.6, 1.0, 0.14));
    ctx.prim_d(
        ctx.sign_cpu,
        MaterialKind::Glass,
        ctx.mats.neon_clinic,
        mtr_sign,
        Vec3::new(1.2, 1.5, 1.2),
    );
    ctx.solid(
        Vec3::new(mtr.x, 1.0, kiosk_z - 0.4),
        Vec3::new(1.2, 1.0, 0.6),
        MaterialKind::Metal,
        ctx.mats.corrugated,
        Vec3::splat(0.3),
        false,
    );
    ctx.lamp(mtr + Vec3::Y * 2.4, 9.0, Vec3::new(1.0, 0.85, 0.4), 3.0);

    // Boundary walls at the new road ends.
    wall_with_gaps(
        ctx,
        true,
        -88.5,
        -8.0,
        8.0,
        0.0,
        5.0,
        &[],
        0.7,
        ctx.mats.concrete,
        Vec3::new(0.5, 0.5, 0.5),
    );
    wall_with_gaps(
        ctx,
        true,
        -72.0,
        -36.5,
        -30.0,
        0.0,
        5.0,
        &[],
        0.7,
        ctx.mats.concrete,
        Vec3::new(0.5, 0.5, 0.5),
    );
    wall_with_gaps(
        ctx,
        true,
        -72.0,
        30.0,
        36.5,
        0.0,
        5.0,
        &[],
        0.7,
        ctx.mats.concrete,
        Vec3::new(0.5, 0.5, 0.5),
    );
    wall_with_gaps(
        ctx,
        false,
        34.2,
        -86.0,
        -78.0,
        0.0,
        5.0,
        &[],
        0.7,
        ctx.mats.concrete,
        Vec3::new(0.5, 0.5, 0.5),
    );

    // Street lighting for the new canyon.
    for &(lx, lz, dir, cyan) in &[
        (-7.8f32, -54.0f32, 1.0f32, true),
        (7.8, -58.0, -1.0, false),
        (-7.8, -80.0, 1.0, false),
        (7.8, -82.0, -1.0, true),
    ] {
        ctx.streetlamp(Vec3::new(lx, 0.2, lz), dir, cyan);
    }
    ctx.lamp(
        Vec3::new(26.0, 3.6, -91.0),
        12.0,
        Vec3::new(1.0, 0.42, 0.20),
        4.0,
    );
    ctx.lamp(
        Vec3::new(24.0, 8.2, -102.0),
        15.0,
        Vec3::new(1.0, 0.30, 0.52),
        4.2,
    );
}

/// Des Voeux warehouse contraband crates on the arcade pavement.
///
/// Phase 3b (`map_hk_v022_gta_interiors`) now owns the relay shack, garage,
/// Neon Dragon frontage and warehouse interiors, so this function only keeps
/// the street-side crate props that the mission anchors point at.
pub(super) fn build_gta_venue_dressing(ctx: &mut DistrictCtx) {
    for &(cx, cy, s, yaw) in &[
        (-45.6f32, 0.75f32, 0.55f32, 0.20f32),
        (-42.6, 0.75, 0.55, -0.15),
        (-45.1, 1.45, 0.35, 0.55),
    ] {
        let crate_box = Mat4::from_translation(Vec3::new(cx, cy, -17.75))
            * Mat4::from_rotation_y(yaw)
            * Mat4::from_scale(Vec3::splat(s));
        ctx.prim_d(
            ctx.bevel_cpu,
            MaterialKind::Wood,
            ctx.mats.planks,
            crate_box,
            Vec3::new(0.66, 0.54, 0.38),
        );
    }
}

/// Prints the Phase 3a GTA anchor summary once while the map builds.
pub(super) fn log_gta_anchor_catalogue() {
    let counts = gta::anchor_counts();
    eprintln!(
        "[HK v0.2.2 GTA] anchors={} storefronts={} registers={} safes={} fixers={} cctv={} boxes={} breakers={} terminals={} cash_waypoints={} missions={} events={}",
        counts.total(),
        counts.storefronts,
        counts.store_registers,
        counts.store_safes,
        counts.fixers,
        counts.cctv,
        counts.neon_security_boxes,
        counts.breaker_boxes,
        counts.bribe_terminals,
        counts.cash_route_waypoints,
        counts.mission_anchors,
        counts.event_areas,
    );
    for fixer in gta::fixers() {
        eprintln!(
            "[HK v0.2.2 GTA] FIXER '{}' role={} venue='{}' pos=({:.1},{:.2},{:.1})",
            fixer.anchor.name,
            fixer.role.label(),
            fixer.venue,
            fixer.anchor.pos.x,
            fixer.anchor.pos.y,
            fixer.anchor.pos.z,
        );
    }
}

/// Prints the exposed raid anchors once while the map builds (data stays in `v021_anchors`).
pub(super) fn log_anchor_catalogue() {
    eprintln!(
        "[HK v0.2.1] Playable bounds min=({:.1},{:.1},{:.1}) max=({:.1},{:.1},{:.1})",
        anchors::PLAYABLE_BOUNDS_MIN.x,
        anchors::PLAYABLE_BOUNDS_MIN.y,
        anchors::PLAYABLE_BOUNDS_MIN.z,
        anchors::PLAYABLE_BOUNDS_MAX.x,
        anchors::PLAYABLE_BOUNDS_MAX.y,
        anchors::PLAYABLE_BOUNDS_MAX.z,
    );
    for a in anchors::extraction_anchors() {
        eprintln!(
            "[HK v0.2.1] EXFIL '{}' id={} pos=({:.1},{:.2},{:.1}) r={:.1} layer={}",
            a.name, a.id, a.pos.x, a.pos.y, a.pos.z, a.radius, a.layer
        );
    }
    for a in anchors::high_value_loot_anchors() {
        eprintln!(
            "[HK v0.2.1] LOOT '{}' id={} pos=({:.1},{:.2},{:.1}) r={:.1} layer={}",
            a.name, a.id, a.pos.x, a.pos.y, a.pos.z, a.radius, a.layer
        );
    }
}

#[cfg(test)]
mod glass_module_tests {
    use super::*;

    /// Facade widths/heights actually used by the HK glass towers and the mall.
    const FACADES: [(f32, f32); 8] = [
        (22.4, 46.0), // Des Voeux curtain tower (x -86)
        (14.0, 42.0), // Queen's Road / LKF curtain tower
        (19.3, 20.6), // Mid-Levels cyber glass midrise
        (18.0, 88.0), // skyline megatower
        (34.2, 13.3), // Mid-Levels mall west face
        (23.0, 13.3), // Mid-Levels mall south face
        (8.0, 2.6),   // single glazing band
        (48.0, 6.0),
    ];

    #[test]
    fn window_module_matches_the_hk_glass_albedo() {
        // One albedo tile is an 8x8 window grid, so glass_uv() has to map a tile
        // to 8 bays x 8 glazing bands in world space.
        let uv = glass_uv(GLASS_TILE_W, GLASS_TILE_H);
        assert!((uv.x - 1.0).abs() < 1e-5 && (uv.y - 1.0).abs() < 1e-5);
        assert!((uv.x * GLASS_TILE_COLS * GLASS_BAY - GLASS_TILE_W).abs() < 1e-4);
    }

    #[test]
    fn floor_height_from_uv_scale_is_a_real_storey() {
        for (w, h) in FACADES {
            let uv = glass_uv(w, h);
            // World height of one albedo window row recovered from the UV scale.
            let row_h = (h / uv.y) / GLASS_TILE_ROWS;
            let floor_h = glass_storey_from_uv(h, uv.y);
            assert!(
                (2.8..=3.2).contains(&floor_h),
                "facade {w}x{h} gives a {floor_h:.2} m floor"
            );
            assert!((row_h - GLASS_BAND).abs() < 0.01);
            // Lit pane inside that row.
            let pane_h = row_h * GLASS_PANE_RATIO;
            assert!(
                (1.4..=2.0).contains(&pane_h),
                "facade {w}x{h} has a {pane_h:.2} m window pane"
            );
            // Mullion bay from the horizontal UV scale.
            let bay_w = (w / uv.x) / GLASS_TILE_COLS;
            assert!(
                (1.2..=2.0).contains(&bay_w),
                "facade {w}x{h} has {bay_w:.2} m mullion spacing"
            );
        }
    }

    #[test]
    fn curtain_wall_helper_keeps_the_storey_module() {
        assert!((GLASS_STOREY - GLASS_BAND - (GLASS_STOREY - GLASS_BAND)).abs() < 1e-6);
        assert!((2.8..=3.2).contains(&GLASS_STOREY));
        assert!((1.4..=2.0).contains(&(GLASS_BAND * GLASS_PANE_RATIO)));
        assert!((1.2..=2.0).contains(&GLASS_BAY));
        // Storey counts the tower helper derives from real heights.
        for h in [42.0f32, 46.0, 24.0, 88.0, 13.3] {
            let storeys = ((h / GLASS_STOREY).round() as usize).max(1);
            let storey_h = h / storeys as f32;
            assert!(
                (2.6..=3.4).contains(&storey_h),
                "h={h} storey={storey_h:.2}"
            );
        }
    }

    #[test]
    fn parked_tram_wheels_sit_on_the_rail_head() {
        // The previous placement used y = 0.2, floating the tyres 0.27 m above
        // the rail head because the bogie height and wheel radius were ignored.
        assert!(
            (TRAM_PARKED_Y - -0.0725).abs() < 1e-6,
            "parked tram origin {}",
            TRAM_PARKED_Y
        );
        let wheel_bottom = TRAM_PARKED_Y + TRAM_BOGIE_Y - TRAM_WHEEL_R;
        assert!(
            (wheel_bottom - TRAM_RAIL_HEAD_Y).abs() < 1e-6,
            "tyre bottom {wheel_bottom} vs rail head {TRAM_RAIL_HEAD_Y}"
        );
        // Bogies must straddle the rail pair, not the 2 m track slab.
        assert!((TRAM_GAUGE_HALF - 1.435 * 0.5).abs() < 1e-4);
    }
}
