use crate::raycast::cast_ray;
use crate::world::{ColliderKind, ColliderTag, HybridPhysicsWorld};
use engine_core::{MaterialKind, SurfaceDamageStyle, SurfaceProps};
use glam::Vec3;
use rapier3d::prelude::ColliderHandle;
use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug)]
pub struct BatchVert {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub tangent: [f32; 4],
}

pub struct BatchImpactResult {
    pub mat_id: usize,
    pub tint: Vec3,
    pub material: MaterialKind,
    pub breached: bool,
    pub smashed: bool,
    pub debris_points: Vec<Vec3>,
    pub debris_shards: Vec<(Vec3, f32)>,
}

/// How one live-destructible batch fails.
///
/// `MaterialKind::props()` is the default for every batch. A facade registry can
/// override it by material ID: the surface ballistics report (`props`), the
/// accumulated damage in one 18 cm spot that opens the surface
/// (`breach_threshold`), and whether the mesh is one-sided massing geometry
/// (`thin_shell`) that the thickness probe can never measure a back face for.
#[derive(Clone, Copy, Debug)]
pub struct DemolitionProfile {
    pub props: SurfaceProps,
    pub breach_threshold: f32,
    pub thin_shell: bool,
    /// Smallest impact radius this surface deforms under. Massing facades set it
    /// so a rifle round leaves a readable crater instead of a decal-only hole:
    /// the engine's own `0.11 m` deform gate is tuned for ported wall meshes.
    pub min_effect_radius: f32,
    /// Sustained fire in one spot keeps widening the opening. Glass shatters
    /// this way by default; a facade policy opts masonry into it so a long burst
    /// on a cladding band reads as a breach rather than a single puncture.
    pub widen_with_sustain: bool,
}

impl DemolitionProfile {
    /// The material's own surface policy and failure threshold.
    pub fn from_material(material: MaterialKind) -> Self {
        let props = material.props();
        Self {
            props,
            breach_threshold: breach_threshold(props.style, props.strength),
            thin_shell: false,
            min_effect_radius: 0.0,
            widen_with_sustain: matches!(props.style, SurfaceDamageStyle::Shatter),
        }
    }

    /// Replaces the surface policy (kind, style, strength, penetration).
    pub fn with_props(mut self, props: SurfaceProps) -> Self {
        self.props = props;
        self.breach_threshold = breach_threshold(props.style, props.strength);
        self
    }

    /// Overrides the accumulated damage that opens the surface.
    pub fn with_threshold(mut self, threshold: f32) -> Self {
        self.breach_threshold = threshold.max(1.0);
        self
    }

    /// Declares the mesh a single-surface shell: no back face exists to probe,
    /// so a strong enough hit opens it like a thin wall.
    pub fn thin_shell(mut self) -> Self {
        self.thin_shell = true;
        self
    }

    /// Raises the impact radius the surface deforms at (`0.0` keeps the engine
    /// default, which skips mesh work for small-arms rounds).
    pub fn with_effect_radius(mut self, radius: f32) -> Self {
        self.min_effect_radius = radius.max(0.0);
        self
    }

    /// Lets sustained fire widen this surface's opening.
    pub fn with_sustain_widening(mut self) -> Self {
        self.widen_with_sustain = true;
        self
    }
}

/// Lazy structural topple state for free-standing props, lamps, trees, and
/// monuments. Standing and settled batches incur zero per-frame work.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CollapseState {
    /// Upright and intact; only evaluated after taking impact damage.
    Standing,
    /// Tipping over around the base hinge axis under gravity.
    Falling {
        pivot: Vec3,
        axis: Vec3,
        angle: f32,
        ang_vel: f32,
        target_angle: f32,
        last_applied_angle: f32,
    },
    /// Landed on the ground and permanently asleep (zero per-frame work).
    Settled,
}

/// Live-destructible world geometry batch supporting procedural radial shattering,
/// conforming adaptive subdivision, surface craters/dents, and thin/thick wall breaches.
pub struct DestructibleBatch {
    pub id: u32,
    pub material: MaterialKind,
    pub material_id: usize,
    pub mesh_id: usize,
    pub tint: Vec3,
    pub snow_weight: f32,
    pub profile: DemolitionProfile,
    pub bmin: Vec3,
    pub bmax: Vec3,
    pub verts: Vec<BatchVert>,
    pub indices: Vec<u32>,
    pub collider: Option<ColliderHandle>,
    pub dirty_mesh: bool,
    pub dirty_collider: bool,
    pub has_hole: bool,
    pub use_compound_collider: bool,
    /// The owning map already submits this mesh through its own LOD ladder
    /// (`map_id`-generated city batches), so the destruction draw pass must not
    /// submit it a second time. Carving still rewrites the shared `mesh_id`.
    pub drawn_by_map: bool,
    pub collapse: CollapseState,
    pub support_dirty: bool,
    hit_seq: usize,
    damage_spots: Vec<(Vec3, f32)>,
}

const MAX_BATCH_LIVE_TRIS: usize = 36_000;
const COMPOUND_TRI_THRESH: usize = 12_000;
const MAX_COMPOUND_CELLS: usize = 160;
/// Only rounds landing inside the same 18 cm spot stack toward a breach, so
/// spraying across a wall leaves a line of bullet-hole decals instead of
/// deleting the whole wall.
const ACCUM_DAMAGE_RADIUS: f32 = 0.18;
/// Kinetic bonus from penetration power. Kept small so a single small-arms
/// round can never trip a breach threshold on its own.
const PEN_ENERGY_BONUS: f32 = 1.5;
/// Thick solid exteriors only open a structural pocket for blast-scale craters
/// (grenades, C4, vehicle impacts); small-arms chips never qualify.
const OPEN_POCKET_MIN_RADIUS: f32 = 0.22;
/// How much wider sustained fire can tear an opening than the first breach.
const MAX_SUSTAIN_GROWTH: f32 = 2.6;

/// Sustained-damage threshold before a surface opens up (breach or pocket).
pub fn breach_threshold(style: SurfaceDamageStyle, strength: f32) -> f32 {
    match style {
        SurfaceDamageStyle::Shatter => 8.0, // glass still pops on one pistol round
        SurfaceDamageStyle::Splinter => 42.0, // thin wood boards need 3-4 rifle rounds
        SurfaceDamageStyle::Crumble => 115.0, // plaster/brick needs ~10 AK rounds
        SurfaceDamageStyle::ChipAndBreach => 185.0 * strength, // reinforced concrete
        SurfaceDamageStyle::DentAndSpark => 240.0, // sheet metal tears only under sustained fire
        SurfaceDamageStyle::Organic => 999.0,
    }
}

impl DestructibleBatch {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        world: &mut HybridPhysicsWorld,
        id: u32,
        material: MaterialKind,
        material_id: usize,
        mesh_id: usize,
        tint: Vec3,
        snow_weight: f32,
        verts: Vec<BatchVert>,
        indices: Vec<u32>,
    ) -> Self {
        Self::new_with_profile(
            world,
            id,
            DemolitionProfile::from_material(material),
            material_id,
            mesh_id,
            tint,
            snow_weight,
            verts,
            indices,
        )
    }

    /// Registers a batch under an explicit demolition profile, which is how the
    /// facade registries tune a material without adding engine enum cases.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_profile(
        world: &mut HybridPhysicsWorld,
        id: u32,
        profile: DemolitionProfile,
        material_id: usize,
        mesh_id: usize,
        tint: Vec3,
        snow_weight: f32,
        verts: Vec<BatchVert>,
        indices: Vec<u32>,
    ) -> Self {
        let material = profile.props.kind;
        let mut bmin = Vec3::splat(f32::MAX);
        let mut bmax = Vec3::splat(f32::MIN);
        for v in &verts {
            let p = Vec3::from(v.pos);
            bmin = bmin.min(p);
            bmax = bmax.max(p);
        }
        if verts.is_empty() {
            bmin = Vec3::ZERO;
            bmax = Vec3::ZERO;
        }
        let use_compound = (indices.len() / 3) > COMPOUND_TRI_THRESH;
        let mut batch = Self {
            id,
            material,
            material_id,
            mesh_id,
            tint,
            snow_weight,
            profile,
            bmin,
            bmax,
            verts,
            indices,
            collider: None,
            dirty_mesh: false,
            dirty_collider: false,
            has_hole: false,
            use_compound_collider: use_compound,
            drawn_by_map: false,
            collapse: CollapseState::Standing,
            support_dirty: false,
            hit_seq: 0,
            damage_spots: Vec::new(),
        };
        batch.rebuild_collider(world);
        batch
    }

    /// Lazily checks whether damage in the lower support zone is severe enough
    /// to topple this batch. Returns `true` if the batch just transitioned from
    /// `Standing` to `Falling`.
    pub fn evaluate_support(&mut self) -> bool {
        self.support_dirty = false;
        if !matches!(self.collapse, CollapseState::Standing) || self.damage_spots.is_empty() {
            return false;
        }
        let size = self.bmax - self.bmin;
        let height = size.y.max(0.0);
        let base_width = size.x.max(size.z).max(0.1);
        // Flat ground/paving slabs never topple.
        if height < 0.85 {
            return false;
        }
        // Big buildings, malls, department stores, and skyscrapers NEVER topple
        // from a few bullets or rockets; they only suffer local spalling/breaches.
        if base_width > 8.5 || height > 22.0 {
            return false;
        }
        let base_top_y = self.bmin.y + (height * 0.38).clamp(0.45, 3.5);
        let center_xz = Vec3::new(
            (self.bmin.x + self.bmax.x) * 0.5,
            self.bmin.y,
            (self.bmin.z + self.bmax.z) * 0.5,
        );
        let mut base_damage = 0.0f32;
        let mut weighted_offset = Vec3::ZERO;
        for &(pos, dmg) in &self.damage_spots {
            if pos.y <= base_top_y {
                base_damage += dmg;
                let off = Vec3::new(pos.x - center_xz.x, 0.0, pos.z - center_xz.z);
                weighted_offset += off * dmg;
            }
        }
        // Threshold scales with footprint and material resistance.
        let mat_scale = match self.material {
            MaterialKind::Glass | MaterialKind::LedScreen => 0.45,
            MaterialKind::Wood => 0.85,
            MaterialKind::Metal => 1.0,
            _ => 1.35,
        };
        let threshold = if base_width <= 2.2 {
            // Street lamps, bollards, narrow tree trunks: 2-3 rifle shots drop them.
            26.0 * mat_scale
        } else if height >= 10.0 {
            // Tall towers / monuments (like Liberation Monument): require heavy
            // sustained demolition (~2-3 direct rockets at the base).
            2800.0 * mat_scale
        } else if base_width <= 5.5 {
            // Medium planters, signs, narrow pillars.
            180.0 * mat_scale
        } else {
            // Wide heavy foundations (5.5..=8.5 m).
            3800.0 * mat_scale
        };
        if base_damage < threshold {
            return false;
        }
        // Tip toward the heavily damaged side (or +X if damage is dead-center).
        let fall_dir = if weighted_offset.length_squared() > 1e-4 {
            weighted_offset.normalize()
        } else {
            Vec3::X
        };
        let axis = Vec3::Y.cross(fall_dir).normalize_or_zero();
        if axis.length_squared() < 0.25 {
            return false;
        }
        self.collapse = CollapseState::Falling {
            pivot: center_xz,
            axis,
            angle: 0.0,
            ang_vel: 0.42,
            target_angle: std::f32::consts::FRAC_PI_2 * 0.96,
            last_applied_angle: 0.0,
        };
        true
    }

    /// For shared multi-prop batches (multiple trees or lamps merged into one
    /// mesh), finds a locally damaged trunk/pole so that single prop AND its
    /// companion canopy/shade batches can topple together with no floating top.
    /// Returns `(pivot, axis, radius, height_cap, is_tree)`.
    pub fn take_local_collapse_trigger(&mut self) -> Option<(Vec3, Vec3, f32, f32, bool)> {
        if !matches!(self.collapse, CollapseState::Standing) || self.damage_spots.is_empty() {
            return None;
        }
        // Only trees (`Organic`/`Wood`) and lamp poles (`Metal`) use shared
        // slender-prop cluster collapse. Wide walls/facades are ignored.
        let is_tree = self.material == MaterialKind::Wood
            || self.profile.props.style == engine_core::SurfaceDamageStyle::Organic;
        let is_pole = self.material == MaterialKind::Metal;
        if !is_tree && !is_pole {
            return None;
        }
        let batch_height = self.bmax.y - self.bmin.y;
        if batch_height < 1.5 || batch_height > 20.0 {
            return None;
        }
        let threshold = if is_tree { 24.0 } else { 22.0 };
        let radius: f32 = if is_tree { 4.2 } else { 2.0 };
        let height_cap = if is_tree { 16.0 } else { 9.5 };
        // Sum nearby damage spots in a tight local column (0.85 m XZ, +-0.7 m Y)
        // so 2-3 rifle shots that land slightly apart still bring a lamp/tree down.
        let mut trigger_idx = None;
        for (i, &(pos_i, _)) in self.damage_spots.iter().enumerate() {
            let mut local_dmg = 0.0f32;
            for &(pos_j, dmg_j) in &self.damage_spots {
                let dx = pos_j.x - pos_i.x;
                let dz = pos_j.z - pos_i.z;
                if dx * dx + dz * dz <= 0.85 * 0.85 && (pos_j.y - pos_i.y).abs() <= 0.75 {
                    local_dmg += dmg_j;
                }
            }
            if local_dmg >= threshold {
                trigger_idx = Some(i);
                break;
            }
        }
        let idx = trigger_idx?;
        let (hit_pos, _) = self.damage_spots[idx];
        // Clear all spots inside this snapped column so it cannot re-trigger.
        self.damage_spots.retain(|&(p, _)| {
            let dx = p.x - hit_pos.x;
            let dz = p.z - hit_pos.z;
            dx * dx + dz * dz > 0.85 * 0.85 || (p.y - hit_pos.y).abs() > 0.75
        });
        // Verify local geometry around `hit_pos` is a slender vertical prop
        // rather than a wide wall/facade stretching far outside the radius.
        let mut local_count = 0usize;
        let mut max_y = hit_pos.y;
        let mut min_y = hit_pos.y;
        let r_check_sq = (radius * 1.1).powi(2);
        let mut xs_min = f32::INFINITY;
        let mut xs_max = f32::NEG_INFINITY;
        for v in &self.verts {
            let p = Vec3::from(v.pos);
            let dx = p.x - hit_pos.x;
            let dz = p.z - hit_pos.z;
            if dx * dx + dz * dz <= r_check_sq && (p.y - hit_pos.y).abs() <= height_cap {
                local_count += 1;
                max_y = max_y.max(p.y);
                min_y = min_y.min(p.y);
                xs_min = xs_min.min(p.x);
                xs_max = xs_max.max(p.x);
            }
        }
        if local_count < 4 || max_y - hit_pos.y < 0.8 {
            return None;
        }
        // Reject broad metal facade panels (poles are narrow).
        if is_pole && (xs_max - xs_min) > 3.2 {
            return None;
        }
        let pivot = Vec3::new(hit_pos.x, min_y.max(hit_pos.y - 1.5), hit_pos.z);
        let fall_dir = Vec3::new(
            if (idx % 2) == 0 { 1.0 } else { -0.7 },
            0.0,
            if (idx % 3) == 0 { 0.8 } else { -0.6 },
        )
        .normalize_or_zero();
        let axis = Vec3::Y.cross(fall_dir).normalize_or_zero();
        Some((pivot, axis, radius, height_cap, is_tree))
    }

    /// Steps an active `Falling` prop around its base hinge. Returns
    /// `Some((landing_pos, impact_speed, height))` once it hits the ground and
    /// transitions to `Settled`, so the caller can spawn fall-damage debris.
    pub fn step_collapse(&mut self, dt: f32) -> Option<(Vec3, f32, f32)> {
        let CollapseState::Falling {
            pivot,
            axis,
            ref mut angle,
            ref mut ang_vel,
            target_angle,
            ref mut last_applied_angle,
        } = self.collapse
        else {
            return None;
        };
        let height = (self.bmax.y - self.bmin.y).max(0.8);
        // Pendulum gravity acceleration around the base hinge.
        let ang_acc = (9.81 / (height * 0.55).max(0.75)) * angle.sin().max(0.22);
        *ang_vel = (*ang_vel + ang_acc * dt).min(6.5);
        *angle = (*angle + *ang_vel * dt).min(target_angle);
        let delta = *angle - *last_applied_angle;
        if delta.abs() > 1e-5 {
            let rot = glam::Quat::from_axis_angle(axis, delta);
            let mut new_min = Vec3::splat(f32::INFINITY);
            let mut new_max = Vec3::splat(f32::NEG_INFINITY);
            for v in &mut self.verts {
                let p = pivot + rot * (Vec3::from(v.pos) - pivot);
                let n = (rot * Vec3::from(v.normal)).normalize_or_zero();
                v.pos = p.to_array();
                v.normal = n.to_array();
                new_min = new_min.min(p);
                new_max = new_max.max(p);
            }
            self.bmin = new_min;
            self.bmax = new_max;
            *last_applied_angle = *angle;
            self.dirty_mesh = true;
            // Collider is rebuilt ONCE on landing to avoid per-frame trimesh stalls.
        }
        if *angle >= target_angle - 1e-4 {
            let impact_speed = *ang_vel * height * 0.7;
            let fall_dir = axis.cross(Vec3::Y).normalize_or_zero();
            let landing_pos = pivot + fall_dir * (height * 0.65) + Vec3::Y * 0.35;
            self.collapse = CollapseState::Settled;
            return Some((landing_pos, impact_speed, height));
        }
        None
    }

    pub fn rebuild_collider(&mut self, world: &mut HybridPhysicsWorld) {
        if let Some(ch) = self.collider.take() {
            world.remove_collider(ch);
        }
        let tri_count = self.indices.len() / 3;
        if tri_count >= 1 && !self.verts.is_empty() {
            let tag = ColliderTag {
                kind: ColliderKind::DestructibleWorldBatch,
                id: self.id,
                material: self.material,
            };
            if tri_count <= COMPOUND_TRI_THRESH && !self.use_compound_collider {
                let pv: Vec<Vec3> = self.verts.iter().map(|v| Vec3::from(v.pos)).collect();
                let pt: Vec<[u32; 3]> = self
                    .indices
                    .chunks_exact(3)
                    .map(|c| [c[0], c[1], c[2]])
                    .collect();
                self.collider = world.add_static_trimesh(pv, pt, tag);
            } else {
                let max_ext = (self.bmax - self.bmin).max_element().max(0.5);
                let mut cell = (max_ext / 10.0).clamp(0.24, 0.42);
                let mut cells: HashMap<[i32; 3], (Vec3, Vec3)> = HashMap::new();
                for _attempt in 0..5 {
                    cells.clear();
                    for tri in self.indices.chunks_exact(3) {
                        let p0 = Vec3::from(self.verts[tri[0] as usize].pos);
                        let p1 = Vec3::from(self.verts[tri[1] as usize].pos);
                        let p2 = Vec3::from(self.verts[tri[2] as usize].pos);
                        let c = (p0 + p1 + p2) * (1.0 / 3.0);
                        let key = [
                            ((c.x - self.bmin.x) / cell).floor() as i32,
                            ((c.y - self.bmin.y) / cell).floor() as i32,
                            ((c.z - self.bmin.z) / cell).floor() as i32,
                        ];
                        let tmin = p0.min(p1).min(p2);
                        let tmax = p0.max(p1).max(p2);
                        cells
                            .entry(key)
                            .and_modify(|(b0, b1)| {
                                *b0 = b0.min(tmin);
                                *b1 = b1.max(tmax);
                            })
                            .or_insert((tmin, tmax));
                    }
                    if cells.len() <= MAX_COMPOUND_CELLS {
                        break;
                    }
                    cell *= 1.35;
                }
                let boxes: Vec<(Vec3, Vec3)> = cells
                    .into_values()
                    .take(MAX_COMPOUND_CELLS)
                    .map(|(cmin, cmax)| {
                        let center = (cmin + cmax) * 0.5;
                        let half =
                            ((cmax - cmin) * 0.5 + Vec3::splat(0.015)).max(Vec3::splat(0.025));
                        (center, half)
                    })
                    .collect();
                self.collider = world.add_static_compound(&boxes, tag);
            }
        }
        self.dirty_collider = false;
    }

    fn snap_hit_to_surface(&self, pos: Vec3) -> Vec3 {
        let mut best_p = pos;
        let mut best_d2 = 0.65 * 0.65;
        let max_v0_d2 = 1.2 * 1.2;
        for tri in self.indices.chunks_exact(3) {
            let p0 = Vec3::from(self.verts[tri[0] as usize].pos);
            if p0.distance_squared(pos) > max_v0_d2 {
                continue;
            }
            let p1 = Vec3::from(self.verts[tri[1] as usize].pos);
            let p2 = Vec3::from(self.verts[tri[2] as usize].pos);
            let cp = closest_point_on_tri(pos, p0, p1, p2);
            let d2 = cp.distance_squared(pos);
            if d2 < best_d2 {
                best_d2 = d2;
                best_p = cp;
            }
        }
        best_p
    }

    pub fn apply_impact(
        &mut self,
        world: &HybridPhysicsWorld,
        raw_hit_pos: Vec3,
        hit_normal: Vec3,
        hit_dir: Vec3,
        radius: f32,
        struct_damage: f32,
        pen_energy: f32,
    ) -> BatchImpactResult {
        self.hit_seq = self.hit_seq.wrapping_add(1);
        let hit_pos = if self.use_compound_collider {
            self.snap_hit_to_surface(raw_hit_pos)
        } else {
            raw_hit_pos
        };
        // A registered facade may demand a readable spall radius even when the
        // round that landed is a small-arms round.
        let radius = radius.max(self.profile.min_effect_radius);
        let props = self.profile.props;
        let accum = self.accumulate_damage(hit_pos, struct_damage);

        // Measure wall thickness & check whether the hit strikes a true double-sided thin slab (<= 0.75m)
        // vs a hollow outer shell or thick solid block. A registered shell cannot
        // have a back face probed (it is one surface by construction), so its
        // profile declares that up front.
        let is_floor_or_roof = hit_normal.y.abs() > 0.72;
        let wall_thickness = if is_floor_or_roof {
            None
        } else {
            probe_wall_thickness(world, hit_pos, hit_dir, 0.75)
        };
        let is_clean_thin_wall =
            wall_thickness.is_some() || (self.profile.thin_shell && !is_floor_or_roof);

        let breach_thresh = self.profile.breach_threshold;

        let strong_enough = (accum + pen_energy * PEN_ENERGY_BONUS) >= breach_thresh;
        let shatter_open = matches!(props.style, SurfaceDamageStyle::Shatter) && strong_enough;
        let can_breach = (is_clean_thin_wall && strong_enough) || shatter_open;
        let eff_r = match props.style {
            SurfaceDamageStyle::Shatter => (radius * 4.2).clamp(0.24, 0.85),
            SurfaceDamageStyle::Splinter => {
                (radius * if can_breach { 1.8 } else { 1.1 }).clamp(0.04, 0.45)
            }
            SurfaceDamageStyle::Crumble => (radius * 1.15).clamp(0.04, 0.55),
            SurfaceDamageStyle::ChipAndBreach => {
                (radius * (1.0 / props.strength.max(0.8))).clamp(0.035, 0.55)
            }
            SurfaceDamageStyle::DentAndSpark => (radius * 0.95).clamp(0.035, 0.38),
            SurfaceDamageStyle::Organic => 0.04,
        };

        // Single non-breaching small-arms rounds skip mesh subdivision and crater
        // deformation entirely: the parallax bullet-hole decals already render a
        // crisp 3D hole at zero mesh/Rapier-collider cost.
        let open_pocket =
            !is_floor_or_roof && !can_breach && strong_enough && radius >= OPEN_POCKET_MIN_RADIUS;
        let needs_mesh_deform =
            can_breach || open_pocket || radius >= 0.11 || accum >= breach_thresh * 0.45;
        if !needs_mesh_deform {
            return BatchImpactResult {
                mat_id: self.material_id,
                tint: self.tint,
                material: self.material,
                breached: false,
                smashed: false,
                debris_points: vec![hit_pos],
                debris_shards: Vec::new(),
            };
        }

        // Conforming adaptive subdivision near impact for lower-poly architectural surfaces
        if self.indices.len() / 3 < MAX_BATCH_LIVE_TRIS {
            let refine_thresh = match props.style {
                SurfaceDamageStyle::Shatter => 0.18,
                SurfaceDamageStyle::DentAndSpark => 0.24,
                _ => 0.25,
            };
            let probe_center = hit_pos + hit_dir * if can_breach { 0.22 } else { 0.0 };
            let refine_r = (eff_r * 1.95).max(0.72);
            self.subdivide_near_impact(probe_center, refine_r, refine_thresh, 7);
        }

        let mut debris_points = Vec::new();
        let mut debris_shards = Vec::new();
        let mut modified = false;
        let seed = self.hit_seq
            ^ ((hit_pos.x * 131.0).round() as i32 as usize)
            ^ (((hit_pos.y * 197.0).round() as i32 as usize) << 8)
            ^ (((hit_pos.z * 251.0).round() as i32 as usize) << 16);

        // Carve triangles when glass shatters, thin walls breach, or a blast rips open a pocket
        if can_breach || open_pocket {
            let shot_dir = hit_dir.normalize_or_zero();
            let carve_depth = if can_breach { 1.1 } else { 0.42 };
            // Sustained fire in one spot keeps widening a shattered surface. The
            // first round that opens it uses the policy radius; every extra
            // magazine torn through the same hole opens it wider, so a long
            // burst on a glass curtain wall or media panel reads as a breach
            // instead of a single 27 cm puncture. Solid masonry keeps its
            // calibrated one-shot pocket size.
            let sustain = if can_breach && self.profile.widen_with_sustain {
                (accum / breach_thresh.max(1.0))
                    .sqrt()
                    .clamp(1.0, MAX_SUSTAIN_GROWTH)
            } else {
                1.0
            };
            let mut kept = Vec::with_capacity(self.indices.len());
            let mut removed_tris: Vec<[u32; 3]> = Vec::new();
            for tri in self.indices.chunks_exact(3) {
                let i0 = tri[0] as usize;
                let i1 = tri[1] as usize;
                let i2 = tri[2] as usize;
                let p0 = Vec3::from(self.verts[i0].pos);
                let p1 = Vec3::from(self.verts[i1].pos);
                let p2 = Vec3::from(self.verts[i2].pos);
                let center = (p0 + p1 + p2) * (1.0 / 3.0);
                let rel = center - hit_pos;
                let along = rel.dot(shot_dir);
                let perp = (rel - shot_dir * along).length();
                let closest_p = closest_point_on_tri(
                    hit_pos + shot_dir * along.clamp(-0.1, carve_depth),
                    p0,
                    p1,
                    p2,
                );
                let c_rel = closest_p - hit_pos;
                let c_perp = (c_rel - shot_dir * c_rel.dot(shot_dir)).length();
                let (lobe_scale, _) =
                    radial_shatter_pattern(hit_pos, hit_normal, center, eff_r, seed, props.style);
                let hole_r = if can_breach {
                    eff_r * sustain
                } else {
                    eff_r * 0.88
                };
                let hit_core = along >= -0.28
                    && along <= carve_depth
                    && (c_perp < hole_r * 0.40 || perp < hole_r * (0.62 + lobe_scale * 0.58));
                if hit_core {
                    modified = true;
                    removed_tris.push([tri[0], tri[1], tri[2]]);
                    if debris_shards.len() < 8 {
                        let tri_ext = (p0.distance(p1).max(p1.distance(p2)).max(p2.distance(p0))
                            * 0.45)
                            .clamp(0.05, 0.24);
                        debris_points.push(center);
                        debris_shards.push((center, tri_ext));
                    }
                    continue;
                }
                kept.extend_from_slice(tri);
            }
            if modified {
                self.indices = kept;
                self.has_hole = true;
                let depth = if shatter_open {
                    wall_thickness.unwrap_or(0.04).clamp(0.02, 0.08)
                } else {
                    wall_thickness.unwrap_or(0.24).clamp(0.14, 0.42)
                };
                self.cap_fracture_boundary(
                    &removed_tris,
                    hit_pos,
                    -hit_normal,
                    shot_dir,
                    depth,
                    !can_breach,
                );
                self.deform_shatter_rim(hit_pos, -hit_normal, eff_r * sustain, seed, props.style);
            }
        } else {
            // Procedural surface crater / crumpled metal dent / spall
            let max_depth = match props.style {
                SurfaceDamageStyle::Crumble => {
                    if is_floor_or_roof {
                        0.14
                    } else {
                        0.24
                    }
                }
                SurfaceDamageStyle::Splinter => 0.14,
                SurfaceDamageStyle::Shatter => 0.16,
                SurfaceDamageStyle::ChipAndBreach => {
                    if is_floor_or_roof {
                        0.11
                    } else {
                        0.22
                    }
                }
                SurfaceDamageStyle::DentAndSpark => 0.095,
                SurfaceDamageStyle::Organic => 0.0,
            };
            let power_scale = (struct_damage / 42.0).clamp(0.50, 1.85);
            modified = self.deform_crater(
                hit_pos,
                -hit_normal,
                eff_r * 1.48,
                max_depth * power_scale.min(1.4),
                props.style,
                hit_normal,
                seed,
            );
            if modified {
                let ring = ((eff_r * 0.55).max(0.12)).min(0.45);
                for k in 0..4 {
                    let ang = k as f32 * 1.57 + (self.hit_seq as f32 * 0.7);
                    let pt =
                        hit_pos + hit_normal * 0.08 + Vec3::new(ang.cos(), 0.35, ang.sin()) * ring;
                    debris_points.push(pt);
                    debris_shards.push((pt, 0.075));
                }
            }
        }

        if modified {
            self.dirty_mesh = true;
            self.dirty_collider = true;
        }

        BatchImpactResult {
            mat_id: self.material_id,
            tint: self.tint,
            material: self.material,
            breached: can_breach && modified,
            smashed: modified,
            debris_points,
            debris_shards,
        }
    }

    fn accumulate_damage(&mut self, pos: Vec3, dmg: f32) -> f32 {
        for (spot_pos, spot_dmg) in &mut self.damage_spots {
            if spot_pos.distance_squared(pos) < ACCUM_DAMAGE_RADIUS * ACCUM_DAMAGE_RADIUS {
                *spot_dmg += dmg;
                return *spot_dmg;
            }
        }
        if self.damage_spots.len() >= 96 {
            self.damage_spots.remove(0);
        }
        self.damage_spots.push((pos, dmg));
        dmg
    }

    fn subdivide_near_impact(&mut self, center: Vec3, radius: f32, min_edge: f32, passes: usize) {
        let canon = |a: u32, b: u32| -> (u32, u32) { if a < b { (a, b) } else { (b, a) } };
        for pass in 0..passes {
            if self.indices.len() / 3 >= MAX_BATCH_LIVE_TRIS {
                break;
            }
            let pass_r = (radius * (0.78_f32).powi(pass as i32)).max(radius * 0.44);
            let r2 = pass_r * pass_r;
            let tri_count = self.indices.len() / 3;
            let mut is_hot = vec![false; tri_count];
            let mut edge_mid: HashMap<(u32, u32), u32> = HashMap::new();
            let mut added_hot = 0usize;

            for ti in 0..tri_count {
                if added_hot >= 220 {
                    break;
                }
                let t0 = self.indices[ti * 3];
                let t1 = self.indices[ti * 3 + 1];
                let t2 = self.indices[ti * 3 + 2];
                let p0 = Vec3::from(self.verts[t0 as usize].pos);
                let p1 = Vec3::from(self.verts[t1 as usize].pos);
                let p2 = Vec3::from(self.verts[t2 as usize].pos);
                let tri_center = (p0 + p1 + p2) * (1.0 / 3.0);
                let max_edge = p0.distance(p1).max(p1.distance(p2)).max(p2.distance(p0));
                let closest_dist2 =
                    closest_point_on_tri(center, p0, p1, p2).distance_squared(center);
                let near = closest_dist2 <= r2
                    || tri_center.distance_squared(center) < (pass_r + max_edge * 0.25).powi(2);

                if near && max_edge > min_edge {
                    is_hot[ti] = true;
                    added_hot += 1;
                    for (ea, eb) in [(t0, t1), (t1, t2), (t2, t0)] {
                        let key = canon(ea, eb);
                        edge_mid
                            .entry(key)
                            .or_insert_with(|| self.push_midpoint(ea as usize, eb as usize));
                    }
                }
            }
            if added_hot == 0 {
                break;
            }

            let old_indices = std::mem::take(&mut self.indices);
            let mut new_indices = Vec::with_capacity(old_indices.len() + added_hot * 9 + 64);
            for (ti, tri) in old_indices.chunks_exact(3).enumerate() {
                let (t0, t1, t2) = (tri[0], tri[1], tri[2]);
                let m01 = edge_mid.get(&canon(t0, t1)).copied();
                let m12 = edge_mid.get(&canon(t1, t2)).copied();
                let m20 = edge_mid.get(&canon(t2, t0)).copied();
                let split_count = m01.is_some() as u8 + m12.is_some() as u8 + m20.is_some() as u8;
                if is_hot[ti] || split_count == 3 {
                    let a = m01.unwrap();
                    let b = m12.unwrap();
                    let c = m20.unwrap();
                    new_indices.extend_from_slice(&[t0, a, c, a, t1, b, c, b, t2, a, b, c]);
                } else if split_count == 1 {
                    let (a, b, c, m_ab) = if let Some(m) = m01 {
                        (t0, t1, t2, m)
                    } else if let Some(m) = m12 {
                        (t1, t2, t0, m)
                    } else {
                        (t2, t0, t1, m20.unwrap())
                    };
                    new_indices.extend_from_slice(&[a, m_ab, c, m_ab, b, c]);
                } else if split_count == 2 {
                    // Rotate so unsplit edge is c->a and split edges are a->b (m_ab) and b->c (m_bc)
                    let (a, b, c, m_ab, m_bc) = if m20.is_none() {
                        (t0, t1, t2, m01.unwrap(), m12.unwrap())
                    } else if m01.is_none() {
                        (t1, t2, t0, m12.unwrap(), m20.unwrap())
                    } else {
                        (t2, t0, t1, m20.unwrap(), m01.unwrap())
                    };
                    new_indices.extend_from_slice(&[m_ab, b, m_bc, a, m_ab, m_bc, a, m_bc, c]);
                } else {
                    new_indices.extend_from_slice(tri);
                }
            }
            self.indices = new_indices;
        }
    }

    fn push_midpoint(&mut self, a: usize, b: usize) -> u32 {
        let va = self.verts[a];
        let vb = self.verts[b];
        let pos = [
            (va.pos[0] + vb.pos[0]) * 0.5,
            (va.pos[1] + vb.pos[1]) * 0.5,
            (va.pos[2] + vb.pos[2]) * 0.5,
        ];
        let n = (Vec3::from(va.normal) + Vec3::from(vb.normal)).normalize_or_zero();
        let t = (Vec3::new(va.tangent[0], va.tangent[1], va.tangent[2])
            + Vec3::new(vb.tangent[0], vb.tangent[1], vb.tangent[2]))
        .normalize_or_zero();
        let idx = self.verts.len() as u32;
        self.verts.push(BatchVert {
            pos,
            normal: n.to_array(),
            uv: [(va.uv[0] + vb.uv[0]) * 0.5, (va.uv[1] + vb.uv[1]) * 0.5],
            tangent: [t.x, t.y, t.z, va.tangent[3]],
        });
        idx
    }

    #[allow(clippy::too_many_arguments)]
    fn deform_crater(
        &mut self,
        center: Vec3,
        push_dir: Vec3,
        radius: f32,
        depth: f32,
        style: SurfaceDamageStyle,
        hit_normal: Vec3,
        seed: usize,
    ) -> bool {
        if depth <= 0.001 || radius <= 0.05 {
            return false;
        }
        let dir = push_dir.normalize_or_zero();
        let mut touched = vec![false; self.verts.len()];
        let mut any = false;
        let r2 = radius * radius;
        for (vi, v) in self.verts.iter_mut().enumerate() {
            let p = Vec3::from(v.pos);
            let vn = Vec3::from(v.normal);
            if vn.dot(hit_normal) < -0.35 {
                continue;
            }
            let d2 = p.distance_squared(center);
            if d2 < r2 {
                let d = d2.sqrt();
                let t = 1.0 - (d / radius);
                let (lobe, crack_w) =
                    radial_shatter_pattern(center, hit_normal, p, radius * 0.65, seed, style);
                let jag = match style {
                    SurfaceDamageStyle::ChipAndBreach | SurfaceDamageStyle::Splinter => {
                        0.42 + lobe * 0.65 + crack_w * 0.45
                    }
                    SurfaceDamageStyle::DentAndSpark => 0.58 + lobe * 0.42 + crack_w * 0.55,
                    _ => 0.60 + lobe * 0.48 + crack_w * 0.35,
                };
                // Crumpled metal buckle lip on outer rim when denting
                let buckle = if matches!(style, SurfaceDamageStyle::DentAndSpark) && t < 0.38 {
                    -(0.38 - t) * 0.28 * depth
                } else {
                    0.0
                };
                let delta = dir * (depth * t * t * jag + buckle);
                v.pos = (p + delta).to_array();
                touched[vi] = true;
                any = true;
            }
        }
        if !any {
            return false;
        }
        self.recompute_touched_normals(&touched);
        true
    }

    fn deform_shatter_rim(
        &mut self,
        center: Vec3,
        inward_dir: Vec3,
        eff_r: f32,
        seed: usize,
        style: SurfaceDamageStyle,
    ) {
        let dir = inward_dir.normalize_or_zero();
        let min_r = eff_r * 0.65;
        let max_r = eff_r * 1.95;
        let max_r2 = max_r * max_r;
        let min_r2 = min_r * min_r;
        let mut touched = vec![false; self.verts.len()];
        let mut any = false;
        let rim_amp = match style {
            SurfaceDamageStyle::DentAndSpark => 0.085,
            SurfaceDamageStyle::Shatter => 0.032,
            SurfaceDamageStyle::Splinter => 0.055,
            _ => 0.045,
        };
        for (vi, v) in self.verts.iter_mut().enumerate() {
            let p = Vec3::from(v.pos);
            let d2 = p.distance_squared(center);
            if d2 >= min_r2 && d2 <= max_r2 {
                let (_, crack_w) = radial_shatter_pattern(center, -dir, p, eff_r, seed, style);
                if crack_w > 0.05 {
                    let d = d2.sqrt();
                    let ring_fade = (1.0 - ((d - eff_r).abs() / eff_r)).clamp(0.0, 1.0);
                    v.pos = (p + dir * (rim_amp * crack_w * ring_fade)).to_array();
                    touched[vi] = true;
                    any = true;
                }
            }
        }
        if any {
            self.recompute_touched_normals(&touched);
        }
    }

    fn recompute_touched_normals(&mut self, touched: &[bool]) {
        let mut n_acc = vec![Vec3::ZERO; self.verts.len()];
        for tri in self.indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if touched[i0] || touched[i1] || touched[i2] {
                let p0 = Vec3::from(self.verts[i0].pos);
                let p1 = Vec3::from(self.verts[i1].pos);
                let p2 = Vec3::from(self.verts[i2].pos);
                let fnrm = (p1 - p0).cross(p2 - p0);
                if touched[i0] {
                    n_acc[i0] += fnrm;
                }
                if touched[i1] {
                    n_acc[i1] += fnrm;
                }
                if touched[i2] {
                    n_acc[i2] += fnrm;
                }
            }
        }
        for (vi, acc) in n_acc.into_iter().enumerate() {
            if touched[vi] && acc.length_squared() > 1e-8 {
                self.verts[vi].normal = acc.normalize().to_array();
            }
        }
    }

    /// Generates solid inner side-jamb walls (and an inner fracture pocket floor when `seal_back`)
    /// along all exposed perimeter edges so broken geometry reveals chunky interior material rather than hollow void.
    fn cap_fracture_boundary(
        &mut self,
        removed_tris: &[[u32; 3]],
        hit_pos: Vec3,
        inward_n: Vec3,
        shot_dir: Vec3,
        depth: f32,
        seal_back: bool,
    ) {
        if removed_tris.is_empty() {
            return;
        }
        let qpos = |p: [f32; 3]| -> [i32; 3] {
            [
                (p[0] * 1000.0).round() as i32,
                (p[1] * 1000.0).round() as i32,
                (p[2] * 1000.0).round() as i32,
            ]
        };

        // Record all directed edges remaining on surviving triangles
        let mut kept_edges: HashMap<([i32; 3], [i32; 3]), (Vec3, Vec3)> =
            HashMap::with_capacity(self.indices.len() / 2);
        let kept_count = self.indices.len() / 3;
        for ti in 0..kept_count {
            let tri = [
                self.indices[ti * 3] as usize,
                self.indices[ti * 3 + 1] as usize,
                self.indices[ti * 3 + 2] as usize,
            ];
            let p = tri.map(|idx| Vec3::from(self.verts[idx].pos));
            if p[0].distance_squared(hit_pos) > 4.0 && p[1].distance_squared(hit_pos) > 4.0 {
                continue;
            }
            let q = tri.map(|idx| qpos(self.verts[idx].pos));
            for e in 0..3 {
                let n = (e + 1) % 3;
                kept_edges.insert((q[e], q[n]), (p[e], p[n]));
            }
        }

        let pocket_center = hit_pos + inward_n.normalize_or_zero() * depth;
        let mut seen_boundary: HashSet<([i32; 3], [i32; 3])> = HashSet::new();
        let push_tri_flat =
            |verts: &mut Vec<BatchVert>, indices: &mut Vec<u32>, a: Vec3, b: Vec3, c: Vec3| {
                let n = (b - a).cross(c - a);
                let len = n.length();
                if len < 1e-6 {
                    return;
                }
                let nrm = (n / len).to_array();
                let tan = (b - a).normalize_or_zero().extend(1.0).to_array();
                let base = verts.len() as u32;
                for pt in [a, b, c] {
                    let uv = if nrm[1].abs() > 0.7 {
                        [pt.x * 1.1, pt.z * 1.1]
                    } else if nrm[0].abs() > nrm[2].abs() {
                        [pt.z * 1.1, pt.y * 1.1]
                    } else {
                        [pt.x * 1.1, pt.y * 1.1]
                    };
                    verts.push(BatchVert {
                        pos: pt.to_array(),
                        normal: nrm,
                        uv,
                        tangent: tan,
                    });
                }
                indices.extend_from_slice(&[base, base + 1, base + 2]);
            };

        let inset = if seal_back { 0.80 } else { 0.96 };
        let recess_dir = if seal_back {
            inward_n.normalize_or_zero()
        } else {
            shot_dir.normalize_or_zero()
        };

        for rtri in removed_tris {
            let rp = rtri.map(|idx| Vec3::from(self.verts[idx as usize].pos));
            let rq = rtri.map(|idx| qpos(self.verts[idx as usize].pos));
            for e in 0..3 {
                let n = (e + 1) % 3;
                // Removed edge rq[e]->rq[n] bordering kept edge rq[n]->rq[e]
                if kept_edges.contains_key(&(rq[n], rq[e])) && seen_boundary.insert((rq[e], rq[n]))
                {
                    let va = rp[n]; // kept edge start -> vb
                    let vb = rp[e];
                    if va.distance_squared(vb) > 2.25 {
                        continue; // guard against stretched spikes on oversized edges
                    }
                    let j_a = 0.85 + 0.30 * angular_noise(hit_pos, va, self.hit_seq + 11);
                    let j_b = 0.85 + 0.30 * angular_noise(hit_pos, vb, self.hit_seq + 23);
                    let va_in = hit_pos + (va - hit_pos) * inset + recess_dir * (depth * j_a);
                    let vb_in = hit_pos + (vb - hit_pos) * inset + recess_dir * (depth * j_b);

                    // Jamb wall facing into the carved hole/pocket
                    push_tri_flat(&mut self.verts, &mut self.indices, vb, va, va_in);
                    push_tri_flat(&mut self.verts, &mut self.indices, vb, va_in, vb_in);

                    if seal_back {
                        // Solid recessed fracture pocket back wall facing out toward the shooter
                        let test_n = (va_in - vb_in).cross(pocket_center - vb_in);
                        if test_n.dot(-recess_dir) >= 0.0 {
                            push_tri_flat(
                                &mut self.verts,
                                &mut self.indices,
                                vb_in,
                                va_in,
                                pocket_center,
                            );
                        } else {
                            push_tri_flat(
                                &mut self.verts,
                                &mut self.indices,
                                va_in,
                                vb_in,
                                pocket_center,
                            );
                        }
                    }
                }
            }
        }
    }
}

fn closest_point_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc).max(1e-6);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

fn probe_wall_thickness(
    world: &HybridPhysicsWorld,
    hit_pos: Vec3,
    dir: Vec3,
    max_thickness: f32,
) -> Option<f32> {
    let d = dir.normalize_or_zero();
    if d.length_squared() < 0.5 {
        return None;
    }
    // Cast backward from max_thickness behind the entry point to detect a genuine thin opposite exit face.
    // Hollow prop interiors (vans, corners > max_thickness) will either hit nothing or hit > max_thickness away -> None.
    let far_pt = hit_pos + d * (max_thickness + 0.06);
    if let Some(back_hit) = cast_ray(world, far_pt, -d, max_thickness + 0.04, true) {
        let thickness = hit_pos.distance(back_hit.pos);
        if thickness >= 0.02 && thickness <= max_thickness {
            return Some(thickness);
        }
    }
    None
}

fn seed_hash01(seed: usize, k: usize) -> f32 {
    let mut x = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (k as u64)
            .wrapping_add(1)
            .wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    ((x & 0xFFFF) as f32) / 65535.0
}

/// Evaluates a procedural multi-lobed radial fracture pattern around `center`:
/// returns `(lobe_scale, crack_weight)` where `lobe_scale` shapes spiky shards and
/// `crack_weight` marks the radial spoke creases around the rim.
fn radial_shatter_pattern(
    center: Vec3,
    normal: Vec3,
    pt: Vec3,
    radius: f32,
    seed: usize,
    style: SurfaceDamageStyle,
) -> (f32, f32) {
    let n = if normal.length_squared() > 0.1 {
        normal.normalize()
    } else {
        Vec3::Y
    };
    let up = if n.y.abs() < 0.92 { Vec3::Y } else { Vec3::Z };
    let t_u = up.cross(n).normalize();
    let t_v = n.cross(t_u);
    let rel = pt - center;
    let x = rel.dot(t_u);
    let y = rel.dot(t_v);
    let stretch_y = if matches!(style, SurfaceDamageStyle::Splinter) {
        0.62
    } else {
        1.0
    };
    let ang = (y * stretch_y).atan2(x).rem_euclid(TAU);

    let mut min_da = f32::MAX;
    let mut best_k = 0usize;
    let spoke_count = 6usize;
    for k in 0..spoke_count {
        let spoke_ang = ((k as f32 + 0.5 + (seed_hash01(seed, k) - 0.5) * 0.45)
            * (TAU / spoke_count as f32))
            .rem_euclid(TAU);
        let mut da = (ang - spoke_ang).abs();
        if da > std::f32::consts::PI {
            da = TAU - da;
        }
        if da < min_da {
            min_da = da;
            best_k = k;
        }
    }
    let half_sector = TAU / (spoke_count as f32 * 2.0);
    let spoke_sharp = (1.0 - (min_da / (half_sector * 0.44)).min(1.0)).powf(2.0);
    let sector_h = seed_hash01(seed ^ 0x51A7, best_k + 17);
    let pos_h = ((rel.x * 13.7 + rel.y * 17.3 + rel.z * 11.1).cos() * 0.5 + 0.5) * 0.25;
    let lobe_scale = (0.54 + 0.52 * sector_h + 0.28 * spoke_sharp + pos_h * 0.15).clamp(0.52, 1.32);

    let dist = (x * x + (y * stretch_y).powi(2)).sqrt();
    let rn = dist / radius.max(0.05);
    let annular = if rn < 0.85 {
        0.0
    } else if rn < 1.05 {
        (rn - 0.85) / 0.20
    } else if rn <= 1.95 {
        1.0 - ((rn - 1.05) / 0.90)
    } else {
        0.0
    };
    let crack_weight = (spoke_sharp * annular).clamp(0.0, 1.0);
    (lobe_scale, crack_weight)
}

fn angular_noise(center: Vec3, pt: Vec3, seed: usize) -> f32 {
    let rel = pt - center;
    let ang = rel.z.atan2(rel.x + rel.y * 0.7);
    let wave = ((ang * 5.0 + seed as f32 * 0.91).sin() * 0.5 + 0.5) * 0.6
        + ((rel.x * 13.7 + rel.y * 17.3 + rel.z * 11.1).cos() * 0.5 + 0.5) * 0.4;
    wave.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_mesh(center: Vec3, half: Vec3) -> (Vec<BatchVert>, Vec<u32>) {
        let min = center - half;
        let max = center + half;
        let corners = [
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(min.x, max.y, max.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(max.x, max.y, min.z),
        ];
        let faces = [
            ([0, 1, 2, 3], [0.0, 0.0, 1.0]),
            ([4, 5, 6, 7], [0.0, 0.0, -1.0]),
            ([3, 2, 7, 6], [0.0, 1.0, 0.0]),
            ([5, 4, 1, 0], [0.0, -1.0, 0.0]),
            ([1, 4, 7, 2], [1.0, 0.0, 0.0]),
            ([5, 0, 3, 6], [-1.0, 0.0, 0.0]),
        ];
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        for (q, n) in faces {
            let b = verts.len() as u32;
            for (k, ci) in q.iter().enumerate() {
                verts.push(BatchVert {
                    pos: corners[*ci].to_array(),
                    normal: n,
                    uv: [(k & 1) as f32, (k >> 1) as f32],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                });
            }
            indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
        }
        (verts, indices)
    }

    #[test]
    fn thin_wall_breaches_while_thick_wall_surface_craters() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let (tv, ti) = box_mesh(Vec3::new(0.0, 1.5, 0.0), Vec3::new(2.0, 1.5, 0.12));
        let mut thin = DestructibleBatch::new(
            &mut world,
            0,
            MaterialKind::Wood,
            0,
            0,
            Vec3::ONE,
            0.0,
            tv,
            ti,
        );
        let (kv, ki) = box_mesh(Vec3::new(8.0, 1.5, 0.0), Vec3::new(2.0, 1.5, 1.1));
        let mut thick = DestructibleBatch::new(
            &mut world,
            1,
            MaterialKind::Stone,
            0,
            0,
            Vec3::ONE,
            0.0,
            kv,
            ki,
        );
        world.step();

        let hit_thin = cast_ray(&world, Vec3::new(0.0, 1.5, -3.0), Vec3::Z, 6.0, true).unwrap();
        let res_thin = thin.apply_impact(
            &world,
            hit_thin.pos,
            hit_thin.normal,
            Vec3::Z,
            0.45,
            95.0,
            4.0,
        );
        thin.rebuild_collider(&mut world);
        assert!(
            res_thin.breached,
            "thin wood wall should punch an irregular hole"
        );
        world.step();
        let after_thin = cast_ray(&world, Vec3::new(0.0, 1.5, -3.0), Vec3::Z, 6.0, true);
        assert!(
            after_thin.is_none(),
            "ray should pass cleanly through breached hole"
        );

        let hit_thick = cast_ray(&world, Vec3::new(8.0, 1.5, -3.0), Vec3::Z, 6.0, true).unwrap();
        let res_thick = thick.apply_impact(
            &world,
            hit_thick.pos,
            hit_thick.normal,
            Vec3::Z,
            0.40,
            65.0,
            2.5,
        );
        thick.rebuild_collider(&mut world);
        assert!(
            !res_thick.breached,
            "2.2m thick stone block must not punch all the way through"
        );
        assert!(
            res_thick.smashed,
            "thick stone block should deform/cap recessed stone pocket"
        );
        world.step();
        let after_thick = cast_ray(&world, Vec3::new(8.0, 1.5, -3.0), Vec3::Z, 6.0, true)
            .expect("recessed pocket back cap must block rays cleanly");
        assert!(
            after_thick.pos.z < 0.0,
            "ray should stop at the solid inner fracture pocket wall, not pass through back face"
        );
    }

    #[test]
    fn procedural_glass_shatters_and_metal_dents_then_tears_open() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let (gv, gi) = box_mesh(Vec3::new(0.0, 1.5, 0.0), Vec3::new(1.5, 1.2, 0.03));
        let mut glass = DestructibleBatch::new(
            &mut world,
            0,
            MaterialKind::Glass,
            0,
            0,
            Vec3::ONE,
            0.0,
            gv,
            gi,
        );
        let (mv, mi) = box_mesh(Vec3::new(6.0, 1.5, 0.0), Vec3::new(1.5, 1.2, 0.14));
        let mut metal = DestructibleBatch::new(
            &mut world,
            1,
            MaterialKind::Metal,
            0,
            0,
            Vec3::ONE,
            0.0,
            mv,
            mi,
        );
        world.step();

        let gh = cast_ray(&world, Vec3::new(0.0, 1.5, -2.5), Vec3::Z, 5.0, true).unwrap();
        let gres = glass.apply_impact(&world, gh.pos, gh.normal, Vec3::Z, 0.35, 34.0, 1.8);
        assert!(
            gres.breached && gres.smashed && glass.has_hole,
            "single shot must procedurally shatter glass"
        );
        glass.rebuild_collider(&mut world);
        world.step();
        assert!(
            cast_ray(&world, Vec3::new(0.0, 1.5, -2.5), Vec3::Z, 5.0, true).is_none(),
            "bullet/ray must pass through shattered glass hole"
        );

        let mh = cast_ray(&world, Vec3::new(6.0, 1.5, -2.5), Vec3::Z, 5.0, true).unwrap();
        let dent_res = metal.apply_impact(&world, mh.pos, mh.normal, Vec3::Z, 0.30, 32.0, 1.0);
        assert!(
            dent_res.smashed && !dent_res.breached,
            "first metal hit should dent without breaching"
        );
        let mut torn_early = false;
        for _ in 0..4 {
            let r = metal.apply_impact(&world, mh.pos, mh.normal, Vec3::Z, 0.30, 32.0, 1.0);
            torn_early |= r.breached;
        }
        assert!(
            !torn_early,
            "four rifle rounds must dent sheet metal without tearing it open"
        );
        let mut torn = false;
        for _ in 0..8 {
            let r = metal.apply_impact(&world, mh.pos, mh.normal, Vec3::Z, 0.30, 32.0, 1.0);
            if r.breached {
                torn = true;
                break;
            }
        }
        assert!(
            torn && metal.has_hole,
            "sustained fire on metal should tear open a jagged hole"
        );
    }

    #[test]
    fn high_poly_compound_collider_supports_impact_and_breach() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        // Subdivide a box into > 12k tris to trigger compound collider mode
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let segs = 48usize;
        let faces = [
            (Vec3::Z, Vec3::X, Vec3::Y),
            (-Vec3::Z, -Vec3::X, Vec3::Y),
            (Vec3::X, -Vec3::Z, Vec3::Y),
            (-Vec3::X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, -Vec3::Z),
            (-Vec3::Y, Vec3::X, Vec3::Z),
        ];
        for (n, u, v) in faces {
            let base = verts.len() as u32;
            let c = Vec3::new(0.0, 1.0, 0.0) + n * 0.25;
            for iy in 0..=segs {
                let fy = iy as f32 / segs as f32 - 0.5;
                for ix in 0..=segs {
                    let fx = ix as f32 / segs as f32 - 0.5;
                    let p = c + u * (fx * 1.4) + v * (fy * 1.4);
                    verts.push(BatchVert {
                        pos: p.to_array(),
                        normal: n.to_array(),
                        uv: [fx + 0.5, fy + 0.5],
                        tangent: [u.x, u.y, u.z, 1.0],
                    });
                }
            }
            let row = (segs + 1) as u32;
            for iy in 0..segs as u32 {
                for ix in 0..segs as u32 {
                    let a = base + iy * row + ix;
                    let b = a + 1;
                    let d = a + row;
                    let e = d + 1;
                    indices.extend_from_slice(&[a, b, e, a, e, d]);
                }
            }
        }
        assert!(indices.len() / 3 > COMPOUND_TRI_THRESH);
        let mut batch = DestructibleBatch::new(
            &mut world,
            7,
            MaterialKind::Concrete,
            0,
            0,
            Vec3::ONE,
            0.0,
            verts,
            indices,
        );
        assert!(batch.use_compound_collider);
        world.step();

        let hit = cast_ray(&world, Vec3::new(0.0, 1.0, -2.5), Vec3::Z, 5.0, true)
            .expect("compound collider should register ray hit");
        // Blast-scale impact (HE grenade / C4 class): the only thing that opens a
        // structural pocket in solid concrete after the v0.2.3 recalibration.
        let res = batch.apply_impact(&world, hit.pos, hit.normal, Vec3::Z, 0.45, 260.0, 4.5);
        assert!(res.breached && res.smashed && !res.debris_shards.is_empty());
        batch.rebuild_collider(&mut world);
        world.step();
        assert!(
            cast_ray(&world, Vec3::new(0.0, 1.0, -2.5), Vec3::Z, 5.0, true).is_none(),
            "compound cells should open after breach"
        );
    }

    /// 4 m x 3 m wall slab centred 1.5 m above the floor, `half_t` metres thick.
    fn slab(
        world: &mut HybridPhysicsWorld,
        id: u32,
        x: f32,
        mat: MaterialKind,
        half_t: f32,
    ) -> DestructibleBatch {
        let (v, i) = box_mesh(Vec3::new(x, 1.5, 0.0), Vec3::new(2.0, 1.5, half_t));
        DestructibleBatch::new(world, id, mat, 0, 0, Vec3::ONE, 0.0, v, i)
    }

    #[test]
    fn breach_threshold_ladder_matches_ballistic_recalibration() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(close(
            breach_threshold(SurfaceDamageStyle::Shatter, 0.18),
            8.0
        ));
        assert!(close(
            breach_threshold(SurfaceDamageStyle::Splinter, 0.65),
            42.0
        ));
        assert!(close(
            breach_threshold(SurfaceDamageStyle::Crumble, 0.45),
            115.0
        ));
        assert!(close(
            breach_threshold(SurfaceDamageStyle::ChipAndBreach, 1.0),
            185.0
        ));
        assert!(close(
            breach_threshold(SurfaceDamageStyle::ChipAndBreach, 1.15),
            212.75
        ));
        assert!(close(
            breach_threshold(SurfaceDamageStyle::DentAndSpark, 2.8),
            240.0
        ));
        assert!(close(
            breach_threshold(SurfaceDamageStyle::Organic, 1.0),
            999.0
        ));
    }

    #[test]
    fn single_small_arms_round_leaves_solid_concrete_intact_while_one_round_shatters_glass() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let mut concrete = slab(&mut world, 0, 0.0, MaterialKind::Concrete, 1.1);
        let mut glass = slab(&mut world, 1, 6.0, MaterialKind::Glass, 0.03);
        world.step();

        let ch = cast_ray(&world, Vec3::new(0.0, 1.5, -3.0), Vec3::Z, 6.0, true).unwrap();
        let tris_before = concrete.indices.len();

        // Deagle .50 AE: carve_radius 0.060 m, struct_damage 14.0, pen 2.8.
        let dres = concrete.apply_impact(&world, ch.pos, ch.normal, Vec3::Z, 0.060, 14.0, 2.8);
        assert!(
            !dres.breached && !dres.smashed,
            "one Deagle round must not open a structural concrete pocket"
        );
        assert_eq!(
            concrete.indices.len(),
            tris_before,
            "one Deagle round must remove zero triangles"
        );

        // AK-47 7.62x39: carve_radius 0.065 m, struct_damage 12.5, pen 2.6.
        let ares = concrete.apply_impact(&world, ch.pos, ch.normal, Vec3::Z, 0.065, 12.5, 2.6);
        assert!(
            !ares.breached && !ares.smashed,
            "one AK round must not open a structural concrete pocket"
        );
        assert_eq!(
            concrete.indices.len(),
            tris_before,
            "small-arms burst below the breach threshold must remove zero triangles"
        );

        let gh = cast_ray(&world, Vec3::new(6.0, 1.5, -3.0), Vec3::Z, 6.0, true).unwrap();
        let gres = glass.apply_impact(&world, gh.pos, gh.normal, Vec3::Z, 0.060, 14.0, 2.8);
        assert!(
            gres.breached && gres.smashed && glass.has_hole,
            "one Deagle round must shatter glass"
        );
    }

    #[test]
    fn sixteen_ak47_rounds_in_18cm_cluster_breach_thin_partition() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        // 0.20 m plasterboard / timber stud partition (Splinter style).
        let mut partition = slab(&mut world, 0, 0.0, MaterialKind::Wood, 0.10);
        world.step();
        let hit = cast_ray(&world, Vec3::new(0.0, 1.5, -3.0), Vec3::Z, 6.0, true).unwrap();

        let tris_before = partition.indices.len();
        let first = partition.apply_impact(&world, hit.pos, hit.normal, Vec3::Z, 0.065, 12.5, 2.6);
        assert!(
            !first.breached && !first.smashed,
            "a single AK round must only chip the partition"
        );
        assert_eq!(
            partition.indices.len(),
            tris_before,
            "a single AK round must remove zero triangles"
        );

        // 15 further rounds, all inside one 18 cm cluster around the same aim point.
        let spread = [
            Vec3::new(0.06, 0.0, 0.0),
            Vec3::new(-0.06, 0.0, 0.0),
            Vec3::new(0.0, 0.06, 0.0),
            Vec3::new(0.0, -0.06, 0.0),
        ];
        let mut breached = false;
        for k in 0..15 {
            let off = spread[k % spread.len()];
            let r = partition.apply_impact(
                &world,
                hit.pos + off,
                hit.normal,
                Vec3::Z,
                0.065,
                12.5,
                2.6,
            );
            breached |= r.breached;
        }
        assert!(
            breached && partition.has_hole,
            "16 AK rounds in an 18 cm cluster must breach the 0.20 m partition"
        );

        partition.rebuild_collider(&mut world);
        world.step();
        assert!(
            cast_ray(&world, Vec3::new(0.0, 1.5, -3.0), Vec3::Z, 6.0, true).is_none(),
            "breached partition must let rays pass through"
        );
    }

    #[test]
    fn concrete_partition_needs_seventeen_ak47_rounds_at_strength_ladder() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        // 185 * 1.15 = 212.75 breach threshold; each AK round adds 12.5 + 2.6 * 1.5 = 16.4,
        // so 16 rounds (203.9) stay short and the 17th (216.4) tips the partition over.
        let mut partition = slab(&mut world, 0, 0.0, MaterialKind::Concrete, 0.10);
        world.step();
        let hit = cast_ray(&world, Vec3::new(0.0, 1.5, -3.0), Vec3::Z, 6.0, true).unwrap();

        let mut breached_at = None;
        for round in 1..=17 {
            let r = partition.apply_impact(&world, hit.pos, hit.normal, Vec3::Z, 0.065, 12.5, 2.6);
            if r.breached {
                breached_at = Some(round);
                break;
            }
        }
        assert_eq!(
            breached_at,
            Some(17),
            "a 0.20 m concrete partition must survive 16 AK rounds and breach on the 17th"
        );
    }
}
