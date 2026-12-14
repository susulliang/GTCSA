use std::collections::VecDeque;
use glam::Vec3;
use rapier3d::prelude::*;
use engine_core::{Aabb, MaterialKind};
use crate::world::{ColliderKind, ColliderTag, HybridPhysicsWorld, to_rapier};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorMode {
    GroundOnly,
    GroundAndEnds,
}

#[derive(Clone, Copy)]
pub struct VoxelCell {
    pub alive: bool,
    pub is_outer: bool,
    pub hp: f32,
}

pub struct RawVoxelMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// Fine-grained destructible wall, snow bank, or thin board with floating-island collapse.
pub struct VoxelWall {
    pub id: u32,
    pub origin: Vec3,
    pub cell_size: Vec3,
    pub dims: [usize; 3],
    pub anchor: AnchorMode,
    pub outer_mat: MaterialKind,
    pub core_mat: MaterialKind,
    pub outer_mat_id: usize,
    pub core_mat_id: usize,
    pub outer_mesh_id: usize,
    pub core_mesh_id: usize,
    pub tint: Vec3,
    pub snow_weight: f32,
    pub cells: Vec<VoxelCell>,
    /// For thin boards/glass/doors: `(current_integrity, max_integrity)`.
    pub thin_integrity: Option<(f32, f32)>,
    pub hit_seq: usize,
    pub collider: Option<ColliderHandle>,
    pub dirty_mesh: bool,
    pub dirty_collider: bool,
}

impl VoxelWall {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        world: &mut HybridPhysicsWorld,
        id: u32,
        origin: Vec3,
        cell_size: Vec3,
        dims: [usize; 3],
        anchor: AnchorMode,
        outer_mat: MaterialKind,
        core_mat: MaterialKind,
        outer_mat_id: usize,
        core_mat_id: usize,
        outer_mesh_id: usize,
        core_mesh_id: usize,
        tint: Vec3,
        snow_weight: f32,
        outer_hp: f32,
        core_hp: f32,
        thin_integrity_max: Option<f32>,
    ) -> Self {
        let total = dims[0] * dims[1] * dims[2];
        let mut cells = Vec::with_capacity(total);
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let is_outer = (x == 0 || x + 1 == dims[0])
                        || (z == 0 || z + 1 == dims[2])
                        || (y + 1 == dims[1]);
                    let n = (((x * 73856093) ^ (y * 19349663) ^ (z * 83492791)) & 0xFF) as f32 / 255.0;
                    let hp_var = if thin_integrity_max.is_some() { 1.0 } else { 0.72 + n * 0.56 };
                    cells.push(VoxelCell {
                        alive: true,
                        is_outer,
                        hp: (if is_outer { outer_hp } else { core_hp }) * hp_var,
                    });
                }
            }
        }
        let mut wall = Self {
            id,
            origin,
            cell_size,
            dims,
            anchor,
            outer_mat,
            core_mat,
            outer_mat_id,
            core_mat_id,
            outer_mesh_id,
            core_mesh_id,
            tint,
            snow_weight,
            cells,
            thin_integrity: thin_integrity_max.map(|m| (m, m)),
            hit_seq: 0,
            collider: None,
            dirty_mesh: true,
            dirty_collider: true,
        };
        wall.rebuild_collider(world);
        wall
    }

    #[inline]
    pub fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.dims[1] + y) * self.dims[0] + x
    }

    /// Carves an irregular cavity (or small bullet hole on thin panels) and collapses floating islands.
    pub fn carve_sphere(
        &mut self,
        hit_world_pos: Vec3,
        radius: f32,
        damage: f32,
        deep_breach: bool,
    ) -> Vec<(Vec3, MaterialKind, bool)> {
        self.hit_seq = self.hit_seq.wrapping_add(1);
        let shot_phase = (self.hit_seq * 2654435761) & 0xFFFF;
        let mut removed = Vec::new();

        // Thin panel logic: first shots punch small bullet holes until integrity drops below threshold (45%)
        let eff_r = if let Some((cur, max)) = &mut self.thin_integrity {
            *cur -= damage;
            if *cur <= *max * 0.45 {
                // Structural failure! Split the entire remaining panel apart
                for z in 0..self.dims[2] {
                    for y in 0..self.dims[1] {
                        for x in 0..self.dims[0] {
                            let i = self.idx(x, y, z);
                            if self.cells[i].alive {
                                self.cells[i].alive = false;
                                let wp = self.origin + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * self.cell_size;
                                removed.push((wp, self.outer_mat, true));
                            }
                        }
                    }
                }
                self.dirty_mesh = true;
                self.dirty_collider = true;
                return removed;
            }
            // Small single-hole punch on thin material
            self.cell_size.x.max(self.cell_size.z) * 0.95
        } else {
            radius
        };

        let rel = (hit_world_pos - self.origin) / self.cell_size;
        let max_r = eff_r * if self.thin_integrity.is_some() { 1.0 } else { 1.45 };
        let rx = (max_r / self.cell_size.x).ceil() as isize + 1;
        let ry = (max_r / self.cell_size.y).ceil() as isize + 1;
        let rz = (max_r / self.cell_size.z).ceil() as isize + 1;
        let cx = rel.x.floor() as isize;
        let cy = rel.y.floor() as isize;
        let cz = rel.z.floor() as isize;

        let x0 = (cx - rx).max(0) as usize;
        let x1 = ((cx + rx) + 1).min(self.dims[0] as isize).max(0) as usize;
        let y0 = (cy - ry).max(0) as usize;
        let y1 = ((cy + ry) + 1).min(self.dims[1] as isize).max(0) as usize;
        let z0 = (cz - rz).max(0) as usize;
        let z1 = ((cz + rz) + 1).min(self.dims[2] as isize).max(0) as usize;

        let hit_x = cx.clamp(0, self.dims[0] as isize - 1) as usize;
        let hit_y = cy.clamp(0, self.dims[1] as isize - 1) as usize;
        let hit_z = cz.clamp(0, self.dims[2] as isize - 1) as usize;
        let hit_is_outer = self.cells[self.idx(hit_x, hit_y, hit_z)].is_outer;

        for z in z0..z1 {
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = self.idx(x, y, z);
                    if !self.cells[i].alive {
                        continue;
                    }
                    let wp = self.origin + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * self.cell_size;
                    let noise = spatial_noise(x + (shot_phase & 31), y + ((shot_phase >> 5) & 31), z + ((shot_phase >> 10) & 31));
                    let delta = wp - hit_world_pos;
                    let d = if self.thin_integrity.is_some() {
                        delta.length() * (0.85 + noise * 0.3)
                    } else {
                        let ax = 0.72 + ((shot_phase % 5) as f32 * 0.12) + noise * 0.4;
                        let ay = 0.78 + (((shot_phase / 5) % 5) as f32 * 0.12) + (1.0 - noise) * 0.35;
                        let az = 0.80 + noise * 0.45;
                        let aniso = (delta.x * ax).powi(2) + (delta.y * ay).powi(2) + (delta.z * az).powi(2);
                        aniso.sqrt()
                    };
                    let check_r = if self.thin_integrity.is_some() {
                        eff_r
                    } else {
                        eff_r * (0.68 + noise * 0.74)
                    };
                    if d <= check_r {
                        let falloff = (1.0 - d / check_r * 0.6).max(0.25);
                        let layer_mult = if !self.cells[i].is_outer && !deep_breach && hit_is_outer {
                            0.12
                        } else {
                            1.0
                        };
                        self.cells[i].hp -= damage * falloff * layer_mult;
                        if self.cells[i].hp <= 0.0 {
                            let is_outer = self.cells[i].is_outer;
                            let mat = if is_outer { self.outer_mat } else { self.core_mat };
                            self.cells[i].alive = false;
                            self.dirty_mesh = true;
                            self.dirty_collider = true;
                            removed.push((wp, mat, is_outer));
                        }
                    }
                }
            }
        }

        // Fast BFS floating-island pruning so unsupported wall parts don't float in mid-air
        if !removed.is_empty() {
            let mut fallen = self.prune_floating_islands();
            removed.append(&mut fallen);
        }
        removed
    }

    /// Fast connectivity BFS from grounded/anchored cells; disconnects any floating islands.
    fn prune_floating_islands(&mut self) -> Vec<(Vec3, MaterialKind, bool)> {
        let [nx, ny, nz] = self.dims;
        let total = nx * ny * nz;
        let mut supported = vec![false; total];
        let mut queue = VecDeque::with_capacity(total / 2);

        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = self.idx(x, y, z);
                    if !self.cells[i].alive {
                        continue;
                    }
                    let is_anchor = match self.anchor {
                        AnchorMode::GroundOnly => y == 0,
                        AnchorMode::GroundAndEnds => y == 0 || x == 0 || x + 1 == nx,
                    };
                    if is_anchor {
                        supported[i] = true;
                        queue.push_back((x, y, z));
                    }
                }
            }
        }

        while let Some((x, y, z)) = queue.pop_front() {
            let neighbors = [
                (x.wrapping_sub(1), y, z, x > 0),
                (x + 1, y, z, x + 1 < nx),
                (x, y.wrapping_sub(1), z, y > 0),
                (x, y + 1, z, y + 1 < ny),
                (x, y, z.wrapping_sub(1), z > 0),
                (x, y, z + 1, z + 1 < nz),
            ];
            for (nx_i, ny_i, nz_i, ok) in neighbors {
                if !ok {
                    continue;
                }
                let ni = self.idx(nx_i, ny_i, nz_i);
                if self.cells[ni].alive && !supported[ni] {
                    supported[ni] = true;
                    queue.push_back((nx_i, ny_i, nz_i));
                }
            }
        }

        let mut fallen = Vec::new();
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = self.idx(x, y, z);
                    if self.cells[i].alive && !supported[i] {
                        let is_outer = self.cells[i].is_outer;
                        let mat = if is_outer { self.outer_mat } else { self.core_mat };
                        self.cells[i].alive = false;
                        self.dirty_mesh = true;
                        self.dirty_collider = true;
                        let wp = self.origin + (Vec3::new(x as f32, y as f32, z as f32) + 0.5) * self.cell_size;
                        fallen.push((wp, mat, is_outer));
                    }
                }
            }
        }
        fallen
    }

    pub fn rebuild_collider(&mut self, world: &mut HybridPhysicsWorld) {
        if let Some(old) = self.collider.take() {
            world.remove_collider(old);
        }
        let [nx, ny, nz] = self.dims;
        let mut visited = vec![false; nx * ny * nz];
        let mut shapes: Vec<(Pose, SharedShape)> = Vec::new();
        let cs = self.cell_size;

        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let i = self.idx(x, y, z);
                    if !self.cells[i].alive || visited[i] {
                        continue;
                    }
                    let mut wx = 1;
                    while x + wx < nx && self.cells[self.idx(x + wx, y, z)].alive && !visited[self.idx(x + wx, y, z)] {
                        wx += 1;
                    }
                    let mut wy = 1;
                    'y_grow: while y + wy < ny {
                        for dx in 0..wx {
                            let j = self.idx(x + dx, y + wy, z);
                            if !self.cells[j].alive || visited[j] {
                                break 'y_grow;
                            }
                        }
                        wy += 1;
                    }
                    let mut wz = 1;
                    'z_grow: while z + wz < nz {
                        for dy in 0..wy {
                            for dx in 0..wx {
                                let j = self.idx(x + dx, y + dy, z + wz);
                                if !self.cells[j].alive || visited[j] {
                                    break 'z_grow;
                                }
                            }
                        }
                        wz += 1;
                    }
                    for dz in 0..wz {
                        for dy in 0..wy {
                            for dx in 0..wx {
                                visited[self.idx(x + dx, y + dy, z + dz)] = true;
                            }
                        }
                    }
                    let half = Vector::new(wx as f32 * cs.x * 0.5, wy as f32 * cs.y * 0.5, wz as f32 * cs.z * 0.5);
                    let c = self.origin + Vec3::new(
                        (x as f32 + wx as f32 * 0.5) * cs.x,
                        (y as f32 + wy as f32 * 0.5) * cs.y,
                        (z as f32 + wz as f32 * 0.5) * cs.z,
                    );
                    shapes.push((Pose::from_translation(to_rapier(c)), SharedShape::cuboid(half.x, half.y, half.z)));
                }
            }
        }

        if !shapes.is_empty() {
            let tag = ColliderTag {
                kind: ColliderKind::VoxelWall,
                id: self.id,
                material: self.outer_mat,
            };
            let rb = RigidBodyBuilder::fixed();
            let col = ColliderBuilder::compound(shapes).user_data(tag.pack());
            let (_, ch) = world.inner.insert(rb, col);
            self.collider = Some(ch);
        }
        self.dirty_collider = false;
    }

    pub fn build_greedy_meshes(&mut self) -> (RawVoxelMesh, RawVoxelMesh) {
        self.dirty_mesh = false;
        (self.jagged_for_layer(true), self.jagged_for_layer(false))
    }

    fn vertex_pos_perturbed(&self, gx: usize, gy: usize, gz: usize) -> Vec3 {
        let base = self.origin + Vec3::new(gx as f32, gy as f32, gz as f32) * self.cell_size;
        let [nx, ny, nz] = self.dims;
        let mut touches_dead = false;
        for dz in -1isize..=0 {
            let cz = gz as isize + dz;
            if cz < 0 || cz >= nz as isize {
                continue;
            }
            for dy in -1isize..=0 {
                let cy = gy as isize + dy;
                if cy < 0 || cy >= ny as isize {
                    continue;
                }
                for dx in -1isize..=0 {
                    let cx = gx as isize + dx;
                    if cx < 0 || cx >= nx as isize {
                        continue;
                    }
                    if !self.cells[self.idx(cx as usize, cy as usize, cz as usize)].alive {
                        touches_dead = true;
                    }
                }
            }
        }
        if !touches_dead {
            return base;
        }
        let amt = if self.outer_mat == MaterialKind::Snow { 0.18 } else { 0.24 };
        let j = hash_jitter3(gx, gy, gz) * (self.cell_size * amt);
        let max_b = self.origin + Vec3::new(nx as f32, ny as f32, nz as f32) * self.cell_size;
        (base + j).clamp(self.origin, max_b)
    }

    fn jagged_for_layer(&self, want_outer: bool) -> RawVoxelMesh {
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut tangents = Vec::new();
        let mut indices = Vec::new();

        let dims = self.dims;
        let cs = self.cell_size.to_array();

        for axis in 0..3usize {
            let u_axis = (axis + 1) % 3;
            let v_axis = (axis + 2) % 3;
            let n_dir = dims[axis];
            let nu = dims[u_axis];
            let nv = dims[v_axis];

            for &sign in &[-1isize, 1isize] {
                for slice in 0..n_dir {
                    for iv in 0..nv {
                        for iu in 0..nu {
                            let mut c = [0usize; 3];
                            c[axis] = slice;
                            c[u_axis] = iu;
                            c[v_axis] = iv;
                            let cell = self.cells[self.idx(c[0], c[1], c[2])];
                            if !cell.alive || cell.is_outer != want_outer {
                                continue;
                            }
                            let nb_slice = slice as isize + sign;
                            let exposed = if nb_slice < 0 || nb_slice >= n_dir as isize {
                                true
                            } else {
                                let mut nc = c;
                                nc[axis] = nb_slice as usize;
                                let nb = self.cells[self.idx(nc[0], nc[1], nc[2])];
                                !nb.alive || (want_outer && !nb.is_outer) || (!want_outer && nb.is_outer && !nb.alive)
                            };
                            if !exposed {
                                continue;
                            }

                            let g_plane = if sign > 0 { slice + 1 } else { slice };
                            let uv_pairs = [(iu, iv), (iu + 1, iv), (iu + 1, iv + 1), (iu, iv + 1)];
                            let order = if sign > 0 { [0, 1, 2, 3] } else { [0, 3, 2, 1] };

                            let mut pts = [Vec3::ZERO; 4];
                            let mut q_uvs = [[0.0f32; 2]; 4];
                            for (ci, &oi) in order.iter().enumerate() {
                                let (gu, gv) = uv_pairs[oi];
                                let mut g = [0usize; 3];
                                g[axis] = g_plane;
                                g[u_axis] = gu;
                                g[v_axis] = gv;
                                pts[ci] = self.vertex_pos_perturbed(g[0], g[1], g[2]);
                                q_uvs[ci] = [gu as f32 * cs[u_axis] * 0.5, gv as f32 * cs[v_axis] * 0.5];
                            }

                            for tri_idx in [[0usize, 1, 2], [0, 2, 3]] {
                                let a = pts[tri_idx[0]];
                                let b = pts[tri_idx[1]];
                                let d = pts[tri_idx[2]];
                                let n = (b - a).cross(d - a).normalize_or_zero();
                                let tan = (b - a).normalize_or_zero().extend(1.0);
                                let base = positions.len() as u32;
                                for &ti in &tri_idx {
                                    positions.push(pts[ti].to_array());
                                    normals.push(n.to_array());
                                    uvs.push(q_uvs[ti]);
                                    tangents.push(tan.to_array());
                                }
                                indices.extend_from_slice(&[base, base + 1, base + 2]);
                            }
                        }
                    }
                }
            }
        }

        RawVoxelMesh { positions, normals, uvs, tangents, indices }
    }

    pub fn append_aabbs(&self, out: &mut Vec<Aabb>) {
        let step = 2usize;
        for z in (0..self.dims[2]).step_by(step) {
            for y in (0..self.dims[1]).step_by(step) {
                for x in (0..self.dims[0]).step_by(step) {
                    if self.cells[self.idx(x, y, z)].alive {
                        let min = self.origin + Vec3::new(x as f32, y as f32, z as f32) * self.cell_size;
                        let max = min + self.cell_size * step as f32;
                        out.push(Aabb { min, max });
                    }
                }
            }
        }
    }
}

fn spatial_noise(x: usize, y: usize, z: usize) -> f32 {
    let h = (x.wrapping_mul(374761393))
        ^ (y.wrapping_mul(668265263))
        ^ (z.wrapping_mul(2147483647));
    let h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
}

fn hash_jitter3(x: usize, y: usize, z: usize) -> Vec3 {
    Vec3::new(
        spatial_noise(x, y, z) * 2.0 - 1.0,
        spatial_noise(y + 17, z + 31, x + 7) * 2.0 - 1.0,
        spatial_noise(z + 53, x + 11, y + 29) * 2.0 - 1.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raycast::cast_ray;

    #[test]
    fn floating_top_island_collapses_when_bottom_shot_out() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let mut wall = VoxelWall::new(
            &mut world,
            0,
            Vec3::new(-0.3, 0.0, -0.15),
            Vec3::splat(0.3),
            [2, 4, 1],
            AnchorMode::GroundOnly,
            MaterialKind::Snow,
            MaterialKind::Snow,
            0,
            0,
            0,
            0,
            Vec3::ONE,
            1.0,
            20.0,
            20.0,
            None,
        );
        // Carve out bottom row (y = 0) completely
        let removed = wall.carve_sphere(Vec3::new(0.0, 0.15, 0.0), 0.75, 80.0, true);
        assert_eq!(removed.len(), 8, "all unsupported top cells should collapse with bottom");
        assert!(wall.cells.iter().all(|c| !c.alive));
    }

    #[test]
    fn thin_board_punches_small_hole_then_splits_below_integrity() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let mut board = VoxelWall::new(
            &mut world,
            0,
            Vec3::new(-0.6, 0.0, -0.03),
            Vec3::new(0.15, 0.15, 0.06),
            [8, 8, 1],
            AnchorMode::GroundOnly,
            MaterialKind::Wood,
            MaterialKind::Wood,
            0,
            0,
            0,
            0,
            Vec3::ONE,
            0.0,
            12.0,
            12.0,
            Some(90.0),
        );
        // Shot 1: small hole only
        let r1 = board.carve_sphere(Vec3::new(0.0, 0.6, 0.0), 0.25, 22.0, false);
        assert!(r1.len() <= 4, "first shot should only punch small bullet hole");
        assert!(board.cells.iter().any(|c| c.alive));

        // Shots 2 & 3: drop integrity below 45% -> structural split!
        let _ = board.carve_sphere(Vec3::new(0.15, 0.6, 0.0), 0.25, 35.0, false);
        assert!(board.cells.iter().all(|c| !c.alive), "board should split apart once integrity fails");
    }

    #[test]
    fn voxel_wall_punch_through_hole_allows_ray_pass_through() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let mut wall = VoxelWall::new(
            &mut world,
            0,
            Vec3::new(-1.5, 0.0, -0.3),
            Vec3::splat(0.3),
            [10, 10, 2],
            AnchorMode::GroundOnly,
            MaterialKind::Snow,
            MaterialKind::Snow,
            0,
            0,
            0,
            0,
            Vec3::ONE,
            1.0,
            20.0,
            20.0,
            None,
        );
        world.step();

        let before = cast_ray(&world, Vec3::new(0.0, 1.5, -3.0), Vec3::Z, 6.0, true);
        assert!(before.is_some(), "intact snow wall should block ray");

        let removed = wall.carve_sphere(Vec3::new(0.0, 1.5, 0.0), 0.55, 80.0, true);
        assert!(!removed.is_empty());
        wall.rebuild_collider(&mut world);
        world.step();

        let after = cast_ray(&world, Vec3::new(0.0, 1.5, -3.0), Vec3::Z, 6.0, true);
        assert!(after.is_none(), "carved snow wall should have an actual pass-through hole");
    }
}
