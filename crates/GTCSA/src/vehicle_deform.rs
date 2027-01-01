//! Soft-body plastic deformation solver for vehicles.
//!
//! Uses a lightweight 4×2×6 (48-node) crushable control lattice in vehicle-local
//! space (`bounds_min..=bounds_max`). Impacts (car-vs-structure, car-vs-car,
//! bullets, rockets) push nearby lattice nodes inward with quadratic falloff,
//! add slight sheet-metal buckling on adjacent nodes, and clamp displacement so
//! the chassis never turns inside-out.
//!
//! Dynamic GPU vertex buffers are allocated **lazily** on a vehicle's first
//! impact and re-uploaded via `queue.write_buffer` **only** when `dirty == true`
//! (zero steady-state CPU/GPU cost for undamaged or settled vehicles).
//!
//! Progressive mechanical degradation is derived directly from the lattice:
//! - Front-end crush degrades `engine_health` (throttle / acceleration cap).
//! - Asymmetric front-corner crush induces `steer_pull` and degrades `steer_health`.
//! - Once `total_deform >= 0.85` or `engine_health <= 0.08`, `disabled = true`.

use std::collections::HashMap;

use engine_render::{GpuMesh, Renderer, Vertex};
use glam::{Mat4, Quat, Vec3};

use crate::vehicle_glb::{PartPhase, VehicleGraph};

const NX: usize = 4;
const NY: usize = 2;
const NZ: usize = 6;

/// Progressive mechanical state derived from the soft-body lattice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeformStats {
    pub avg_crush: f32,
    pub front_crush: f32,
    pub rear_crush: f32,
    pub wheel_crush: [f32; 4],
    pub total_deform: f32,
    pub engine_health: f32,
    pub steer_health: f32,
    /// Positive pulls right, negative pulls left (radians equivalent).
    pub steer_pull: f32,
    pub disabled: bool,
}

impl Default for DeformStats {
    fn default() -> Self {
        Self {
            avg_crush: 0.0,
            front_crush: 0.0,
            rear_crush: 0.0,
            wheel_crush: [0.0; 4],
            total_deform: 0.0,
            engine_health: 1.0,
            steer_health: 1.0,
            steer_pull: 0.0,
            disabled: false,
        }
    }
}

/// 4×2×6 plastic deformation lattice in vehicle model space.
#[derive(Clone, Debug)]
pub struct SoftBodyLattice {
    pub bmin: Vec3,
    pub bmax: Vec3,
    /// Displacement vectors for each lattice node `[ix + iy*NX + iz*NX*NY]`.
    disp: [Vec3; NX * NY * NZ],
    pub stats: DeformStats,
}

impl SoftBodyLattice {
    pub fn new(bmin: Vec3, bmax: Vec3) -> Self {
        let size = (bmax - bmin).max(Vec3::splat(0.5));
        Self {
            bmin,
            bmax: bmin + size,
            disp: [Vec3::ZERO; NX * NY * NZ],
            stats: DeformStats::default(),
        }
    }

    #[inline]
    fn idx(ix: usize, iy: usize, iz: usize) -> usize {
        ix + iy * NX + iz * NX * NY
    }

    fn rest_node(&self, ix: usize, iy: usize, iz: usize) -> Vec3 {
        let u = ix as f32 / (NX - 1) as f32;
        let v = iy as f32 / (NY - 1) as f32;
        let w = iz as f32 / (NZ - 1) as f32;
        Vec3::new(
            self.bmin.x + u * (self.bmax.x - self.bmin.x),
            self.bmin.y + v * (self.bmax.y - self.bmin.y),
            self.bmin.z + w * (self.bmax.z - self.bmin.z),
        )
    }

    /// Applies a plastic impact dent in vehicle model space.
    /// `local_dir` should point **into** the vehicle body.
    pub fn apply_impact(
        &mut self,
        local_pos: Vec3,
        local_dir: Vec3,
        strength: f32,
        radius: f32,
    ) -> DeformStats {
        let dir = local_dir.normalize_or_zero();
        if dir.length_squared() < 1e-6 || strength <= 0.0 || radius <= 0.05 {
            return self.stats;
        }
        let size = self.bmax - self.bmin;
        let max_disp = Vec3::new(size.x * 0.48, size.y * 0.44, size.z * 0.42);
        let center = (self.bmin + self.bmax) * 0.5;
        let inv_r = 1.0 / radius;

        for iz in 0..NZ {
            for iy in 0..NY {
                for ix in 0..NX {
                    let rest = self.rest_node(ix, iy, iz);
                    let to_node = rest - local_pos;
                    let dist = to_node.length();
                    let t = (dist * inv_r).clamp(0.0, 1.65);
                    if t < 1.0 {
                        // Strong primary plastic crush inward along impact direction
                        let falloff = (1.0 - t) * (1.0 - t);
                        let mut delta = dir * (strength * 1.45 * falloff);
                        // Sheet-metal upward fold/pop on hood, fenders, and roof edges
                        if iy == 1 {
                            delta.y += strength * falloff * 0.36;
                        }
                        let i = Self::idx(ix, iy, iz);
                        self.disp[i] = (self.disp[i] + delta).clamp(-max_disp, max_disp);
                    } else if t < 1.60 {
                        // Pronounced outward crumple ridge buckling on neighboring ribs
                        let ring = 1.0 - (t - 1.0) / 0.60;
                        let out_dir = (rest - center).normalize_or_zero();
                        let buckle = Vec3::new(out_dir.x, 0.32, out_dir.z).normalize_or_zero();
                        let i = Self::idx(ix, iy, iz);
                        self.disp[i] = (self.disp[i] + buckle * (strength * ring * 0.28))
                            .clamp(-max_disp, max_disp);
                    }
                }
            }
        }
        self.recompute_stats();
        self.stats
    }

    fn recompute_stats(&mut self) {
        let size = (self.bmax - self.bmin).max(Vec3::splat(0.5));
        let ref_m = (size.x * 0.34).max(0.45);
        let mut sum = 0.0f32;
        let mut front_max = 0.0f32;
        let mut front_sum = 0.0f32;
        let mut front_n = 0.0f32;
        let mut rear_max = 0.0f32;
        let mut rear_sum = 0.0f32;
        let mut rear_n = 0.0f32;
        let mut fl_max = 0.0f32;
        let mut fr_max = 0.0f32;
        let mut rl_max = 0.0f32;
        let mut rr_max = 0.0f32;

        for iz in 0..NZ {
            for iy in 0..NY {
                for ix in 0..NX {
                    let mag = (self.disp[Self::idx(ix, iy, iz)].length() / ref_m).clamp(0.0, 1.4);
                    sum += mag;
                    // `-Z` is forward in VehicleGraph model space.
                    if iz <= 1 {
                        front_sum += mag;
                        front_n += 1.0;
                        front_max = front_max.max(mag);
                        if ix <= 1 {
                            fl_max = fl_max.max(mag);
                        } else {
                            fr_max = fr_max.max(mag);
                        }
                    } else if iz >= NZ - 2 {
                        rear_sum += mag;
                        rear_n += 1.0;
                        rear_max = rear_max.max(mag);
                        if ix <= 1 {
                            rl_max = rl_max.max(mag);
                        } else {
                            rr_max = rr_max.max(mag);
                        }
                    }
                }
            }
        }
        let avg_crush = (sum / (NX * NY * NZ) as f32).clamp(0.0, 1.0);
        let front_avg = (front_sum / front_n.max(1.0)).clamp(0.0, 1.0);
        let rear_avg = (rear_sum / rear_n.max(1.0)).clamp(0.0, 1.0);
        let front_crush = (front_max * 0.65 + front_avg * 0.35).clamp(0.0, 1.0);
        let rear_crush = (rear_max * 0.65 + rear_avg * 0.35).clamp(0.0, 1.0);
        let wheel_crush = [
            fl_max.clamp(0.0, 1.0),
            fr_max.clamp(0.0, 1.0),
            rl_max.clamp(0.0, 1.0),
            rr_max.clamp(0.0, 1.0),
        ];
        let total_deform =
            (avg_crush * 0.35 + front_crush * 0.50 + rear_crush * 0.15).clamp(0.0, 1.0);
        let engine_health = (1.0 - front_crush * 0.92 - avg_crush * 0.25).clamp(0.0, 1.0);
        let front_wheel_avg = (wheel_crush[0] + wheel_crush[1]) * 0.5;
        let steer_health = (1.0 - front_wheel_avg * 0.65).clamp(0.2, 1.0);
        // Pulling toward the more crushed front corner.
        let steer_pull = ((wheel_crush[1] - wheel_crush[0]) * 0.45).clamp(-0.35, 0.35);
        let disabled = total_deform >= 0.80 || engine_health <= 0.12;

        self.stats = DeformStats {
            avg_crush,
            front_crush,
            rear_crush,
            wheel_crush,
            total_deform,
            engine_health,
            steer_health,
            steer_pull,
            disabled,
        };
    }

    /// Trilinearly interpolates the lattice displacement for a model-space point.
    pub fn sample_displacement(&self, p: Vec3) -> Vec3 {
        let size = (self.bmax - self.bmin).max(Vec3::splat(1e-4));
        let u = ((p.x - self.bmin.x) / size.x).clamp(0.0, 1.0) * (NX - 1) as f32;
        let v = ((p.y - self.bmin.y) / size.y).clamp(0.0, 1.0) * (NY - 1) as f32;
        let w = ((p.z - self.bmin.z) / size.z).clamp(0.0, 1.0) * (NZ - 1) as f32;

        let ix0 = (u.floor() as usize).min(NX - 2);
        let iy0 = (v.floor() as usize).min(NY - 2);
        let iz0 = (w.floor() as usize).min(NZ - 2);
        let fu = u - ix0 as f32;
        let fv = v - iy0 as f32;
        let fw = w - iz0 as f32;

        let c000 = self.disp[Self::idx(ix0, iy0, iz0)];
        let c100 = self.disp[Self::idx(ix0 + 1, iy0, iz0)];
        let c010 = self.disp[Self::idx(ix0, iy0 + 1, iz0)];
        let c110 = self.disp[Self::idx(ix0 + 1, iy0 + 1, iz0)];
        let c001 = self.disp[Self::idx(ix0, iy0, iz0 + 1)];
        let c101 = self.disp[Self::idx(ix0 + 1, iy0, iz0 + 1)];
        let c011 = self.disp[Self::idx(ix0, iy0 + 1, iz0 + 1)];
        let c111 = self.disp[Self::idx(ix0 + 1, iy0 + 1, iz0 + 1)];

        let c00 = c000.lerp(c100, fu);
        let c10 = c010.lerp(c110, fu);
        let c01 = c001.lerp(c101, fu);
        let c11 = c011.lerp(c111, fu);
        let c0 = c00.lerp(c10, fv);
        let c1 = c01.lerp(c11, fv);
        c0.lerp(c1, fw)
    }

    /// Deforms a slice of vertices in part-local space using `part_rest` to map
    /// into chassis model space and back, adding deterministic sheet-metal
    /// crinkle folds and recomputing vertex normals so PBR specular highlights
    /// break sharply across every dent and crease.
    pub fn deform_vertices_with_normals(
        &self,
        rest_verts: &[Vertex],
        indices: &[u32],
        part_rest: Mat4,
        is_door: bool,
        out: &mut Vec<Vertex>,
    ) {
        let inv_rest = part_rest.inverse();
        let door_boost = if is_door { 1.35 } else { 1.0 };
        out.clear();
        out.reserve(rest_verts.len());
        for v in rest_verts {
            let local_p = Vec3::from(v.pos);
            let chassis_p = part_rest.transform_point3(local_p);
            let mut d = self.sample_displacement(chassis_p) * door_boost;
            let mag = d.length();
            if mag > 0.015 {
                // Deterministic high-frequency crinkle fold keyed to rest coords
                // so shared seam vertices stay watertight while flat panels crumple.
                let fx = (chassis_p.z * 9.5 + chassis_p.y * 6.0).sin();
                let fy = (chassis_p.x * 11.0 + chassis_p.z * 7.5).cos();
                let fz = (chassis_p.y * 10.0 - chassis_p.x * 8.0).sin();
                let crinkle = Vec3::new(fx, fy * 0.65, fz) * (mag * 0.16).min(0.14);
                d += crinkle;
                // Slightly droop damaged doors so they read visibly sprung/ajar.
                if is_door {
                    d.y -= (mag * 0.12).min(0.08);
                }
            }
            let new_chassis = chassis_p + d;
            let new_local = inv_rest.transform_point3(new_chassis);
            out.push(Vertex {
                pos: new_local.into(),
                normal: v.normal,
                uv: v.uv,
                tangent: v.tangent,
            });
        }
        // Recompute smooth vertex normals across deformed triangles so dents
        // catch dramatic sunlight & shadows immediately.
        if !indices.is_empty() && !out.is_empty() {
            let mut acc = vec![Vec3::ZERO; out.len()];
            for tri in indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 >= out.len() || i1 >= out.len() || i2 >= out.len() {
                    continue;
                }
                let p0 = Vec3::from(out[i0].pos);
                let p1 = Vec3::from(out[i1].pos);
                let p2 = Vec3::from(out[i2].pos);
                let fnrm = (p1 - p0).cross(p2 - p0);
                if fnrm.length_squared() > 1e-10 {
                    acc[i0] += fnrm;
                    acc[i1] += fnrm;
                    acc[i2] += fnrm;
                }
            }
            for (v, n) in out.iter_mut().zip(acc.into_iter()) {
                if n.length_squared() > 1e-10 {
                    v.normal = n.normalize().into();
                }
            }
        }
    }
}

struct DeformablePart {
    lod0_part_idx: usize,
    mesh_id: usize,
    rest_mat: Mat4,
    is_door: bool,
    rest_verts: Vec<Vertex>,
    indices: Vec<u32>,
    scratch_verts: Vec<Vertex>,
}

struct DeformableVehicle {
    lattice: SoftBodyLattice,
    parts: Vec<DeformablePart>,
    /// Parallel to LOD0 parts of `VehicleRenderSet`.
    mesh_overrides: Vec<Option<usize>>,
    dirty: bool,
    announced_disable: bool,
}

/// Manages lazy per-vehicle soft-body deformation lattices & dynamic GPU meshes.
#[derive(Default)]
pub struct VehicleDeformPool {
    entries: HashMap<u32, DeformableVehicle>,
}

impl VehicleDeformPool {
    pub fn stats(&self, vehicle_id: u32) -> DeformStats {
        self.entries
            .get(&vehicle_id)
            .map(|e| e.lattice.stats)
            .unwrap_or_default()
    }

    pub fn mesh_overrides(&self, vehicle_id: u32) -> Option<&[Option<usize>]> {
        self.entries
            .get(&vehicle_id)
            .map(|e| e.mesh_overrides.as_slice())
    }

    #[allow(dead_code)]
    pub fn remove(&mut self, vehicle_id: u32) {
        self.entries.remove(&vehicle_id);
    }

    /// Converts a world-space impact into vehicle model space (`-Z` forward),
    /// lazily allocates dynamic body meshes for this vehicle on its first hit,
    /// and applies a plastic dent to its soft-body lattice.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_world_impact(
        &mut self,
        renderer: &mut Renderer,
        vehicle_id: u32,
        graph: &VehicleGraph,
        vehicle_pos: Vec3,
        vehicle_rot: Quat,
        world_hit_pos: Vec3,
        world_push_dir: Vec3,
        strength: f32,
        radius: f32,
    ) -> DeformStats {
        let entry = self.entries.entry(vehicle_id).or_insert_with(|| {
            let bmin = graph.bounds_min;
            let bmax = graph.bounds_max;
            let lattice = SoftBodyLattice::new(bmin, bmax);
            let lod0_parts: Vec<_> = graph.parts.iter().filter(|p| p.lod == 0).collect();
            let mut mesh_overrides = vec![None; lod0_parts.len()];
            let mut parts = Vec::new();
            for (idx, part) in lod0_parts.iter().enumerate() {
                // Deform body & doors (keep spinning tyres round so they roll cleanly).
                if matches!(part.phase, PartPhase::Body | PartPhase::DoorDriver { .. }) {
                    let cpu = part.cpu_mesh();
                    if cpu.verts.is_empty() || cpu.indices.is_empty() {
                        continue;
                    }
                    let mesh_id = renderer.add_mesh(GpuMesh::from_raw_dynamic(
                        &renderer.ctx.device,
                        &format!("veh_deform_{vehicle_id}_{idx}"),
                        &cpu.verts,
                        &cpu.indices,
                    ));
                    renderer.meshes[mesh_id].double_sided = true;
                    let is_door = matches!(part.phase, PartPhase::DoorDriver { .. })
                        || part.node.to_ascii_lowercase().contains("door");
                    mesh_overrides[idx] = Some(mesh_id);
                    parts.push(DeformablePart {
                        lod0_part_idx: idx,
                        mesh_id,
                        rest_mat: part.rest,
                        is_door,
                        rest_verts: cpu.verts,
                        indices: cpu.indices,
                        scratch_verts: Vec::new(),
                    });
                }
            }
            DeformableVehicle {
                lattice,
                parts,
                mesh_overrides,
                dirty: false,
                announced_disable: false,
            }
        });

        let inv_rot = vehicle_rot.inverse();
        let local_pos = inv_rot * (world_hit_pos - vehicle_pos);
        let local_dir = (inv_rot * world_push_dir).normalize_or_zero();
        let stats = entry
            .lattice
            .apply_impact(local_pos, local_dir, strength, radius);
        entry.dirty = true;

        if stats.disabled && !entry.announced_disable {
            entry.announced_disable = true;
            println!(
                "[deform] vehicle #{vehicle_id} DISABLED (total={:.0}% front={:.0}% engine={:.0}%)",
                stats.total_deform * 100.0,
                stats.front_crush * 100.0,
                stats.engine_health * 100.0
            );
        }
        stats
    }

    /// Uploads only dirty dynamic vehicle vertex buffers to the GPU.
    pub fn flush_dirty(&mut self, renderer: &Renderer) {
        for entry in self.entries.values_mut() {
            if !entry.dirty {
                continue;
            }
            for part in &mut entry.parts {
                let _ = part.lod0_part_idx;
                entry.lattice.deform_vertices_with_normals(
                    &part.rest_verts,
                    &part.indices,
                    part.rest_mat,
                    part.is_door,
                    &mut part.scratch_verts,
                );
                if let Some(mesh) = renderer.meshes.get(part.mesh_id) {
                    mesh.write_vertices(&renderer.ctx.queue, &part.scratch_verts);
                }
            }
            entry.dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_impact_crushes_nose_and_degrades_engine() {
        let mut lat = SoftBodyLattice::new(Vec3::new(-0.9, 0.0, -2.3), Vec3::new(0.9, 1.5, 2.3));
        assert_eq!(lat.stats.engine_health, 1.0);
        assert!(!lat.stats.disabled);

        // Hit the front bumper (`-Z` is forward) inward (`+Z`).
        let s1 = lat.apply_impact(Vec3::new(0.0, 0.6, -2.2), Vec3::Z, 0.38, 1.4);
        assert!(s1.front_crush > 0.10, "front_crush={}", s1.front_crush);
        assert!(
            s1.engine_health < 0.92,
            "engine_health={}",
            s1.engine_health
        );
        let d_front = lat.sample_displacement(Vec3::new(0.0, 0.6, -2.2));
        assert!(
            d_front.z > 0.04,
            "front should crush inward (+Z): {d_front}"
        );
        let d_rear = lat.sample_displacement(Vec3::new(0.0, 0.6, 2.2));
        assert!(d_rear.length() < 0.02, "rear should stay intact: {d_rear}");

        // Heavy repeated frontal collisions eventually disable the vehicle.
        for _ in 0..16 {
            lat.apply_impact(Vec3::new(0.0, 0.6, -2.1), Vec3::Z, 0.55, 2.0);
            lat.apply_impact(Vec3::new(0.5, 0.6, -0.5), Vec3::NEG_X, 0.45, 2.0);
            lat.apply_impact(Vec3::new(-0.5, 0.6, 1.5), Vec3::X, 0.45, 2.0);
        }
        assert!(lat.stats.disabled, "expected disabled: {:?}", lat.stats);
        assert!(lat.stats.engine_health <= 0.15);
    }

    #[test]
    fn asymmetric_front_hit_induces_steer_pull() {
        let mut lat = SoftBodyLattice::new(Vec3::new(-0.9, 0.0, -2.3), Vec3::new(0.9, 1.5, 2.3));
        let s = lat.apply_impact(Vec3::new(0.85, 0.5, -1.8), Vec3::NEG_X, 0.45, 1.2);
        assert!(
            s.steer_pull > 0.02,
            "right-front crush should pull right: {s:?}"
        );
        assert!(s.steer_health < 1.0);
    }
}
