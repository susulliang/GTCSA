use crate::fracture_prop::FractureProp;
use crate::mesh_destruction::{BatchImpactResult, DestructibleBatch};
use crate::voxel_wall::VoxelWall;
use crate::world::{ColliderKind, ColliderTag, HybridPhysicsWorld};
use engine_core::{Aabb, MaterialKind};
use glam::{Mat4, Vec3};
use rapier3d::prelude::{ColliderHandle, RigidBodyHandle};

pub struct WallCell {
    pub center: Vec3,
    pub half: Vec3,
    pub hp: f32,
    pub alive: bool,
    pub collider: Option<ColliderHandle>,
}

/// A structural wall subdivided into breachable cells.
pub struct DestructibleWall {
    pub id: u32,
    pub material: MaterialKind,
    pub tint: Vec3,
    pub cells: Vec<WallCell>,
}

/// A standalone destructible prop (wooden crate, glass pane, barrel) that fractures into chunks.
pub struct DestructibleProp {
    pub id: u32,
    pub center: Vec3,
    pub half: Vec3,
    pub material: MaterialKind,
    pub tint: Vec3,
    pub hp: f32,
    pub alive: bool,
    pub collider: Option<ColliderHandle>,
}

/// Hard ceiling for live debris chunks (Ultra preset uses 220).
const MAX_DEBRIS_CHUNKS: usize = 220;
/// Historical default before quality presets existed.
const DEFAULT_DEBRIS_CHUNKS: usize = 180;

pub struct DebrisChunk {
    pub body: RigidBodyHandle,
    pub half: Vec3,
    pub material: MaterialKind,
    pub material_id: usize,
    pub shard_variant: usize,
    pub tint: Vec3,
    pub ttl: f32,
}

/// Manages fine-grained voxel walls, sliced-model fracture props, and falling ceramic/rubble shards.
pub struct DestructionSystem {
    pub walls: Vec<DestructibleWall>,
    pub props: Vec<DestructibleProp>,
    pub voxel_walls: Vec<VoxelWall>,
    pub fracture_props: Vec<FractureProp>,
    pub mesh_batches: Vec<DestructibleBatch>,
    pub debris: Vec<DebrisChunk>,
    /// Runtime budget for live debris chunks, driven by the render quality preset.
    pub debris_cap: usize,
    pub gi_dirty_points: Vec<Vec3>,
    pub structure_changed: bool,
    rng_state: u64,
}

impl DestructionSystem {
    pub fn new() -> Self {
        Self {
            walls: Vec::new(),
            props: Vec::new(),
            voxel_walls: Vec::new(),
            fracture_props: Vec::new(),
            mesh_batches: Vec::new(),
            debris: Vec::new(),
            debris_cap: DEFAULT_DEBRIS_CHUNKS,
            gi_dirty_points: Vec::new(),
            structure_changed: false,
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }

    /// Updates the live debris budget (quality preset). Existing chunks above the
    /// new cap are drained by `push_debris` on the next spawn.
    pub fn set_debris_cap(&mut self, cap: usize) {
        self.debris_cap = cap.clamp(1, MAX_DEBRIS_CHUNKS);
    }

    fn next_f32(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        ((x >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn pick_shard_variant(&mut self, mat: MaterialKind, is_tile_or_thin: bool) -> usize {
        let r = (self.next_f32() * 1000.0) as usize;
        if is_tile_or_thin
            || mat == MaterialKind::Glass
            || mat == MaterialKind::Metal
            || mat == MaterialKind::LedScreen
        {
            r % 6 // FlatSlab variants 0..6
        } else if mat == MaterialKind::Wood {
            6 + (r % 5) // WoodSplinter variants 6..11
        } else {
            11 + (r % 7) // CraggyRubble variants 11..18
        }
    }

    pub fn add_wall(
        &mut self,
        world: &mut HybridPhysicsWorld,
        origin: Vec3,
        cell_size: Vec3,
        dims: [usize; 3],
        material: MaterialKind,
        tint: Vec3,
        cell_hp: f32,
    ) {
        let wall_id = self.walls.len() as u32;
        let half = cell_size * 0.5;
        let mut cells = Vec::with_capacity(dims[0] * dims[1] * dims[2]);
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let cell_idx = cells.len() as u32;
                    let center = origin
                        + Vec3::new(
                            (x as f32 + 0.5) * cell_size.x,
                            (y as f32 + 0.5) * cell_size.y,
                            (z as f32 + 0.5) * cell_size.z,
                        );
                    let packed_id = (wall_id << 16) | (cell_idx & 0xFFFF);
                    let col = world.add_static_box(
                        center,
                        half,
                        ColliderTag {
                            kind: ColliderKind::DestructibleCell,
                            id: packed_id,
                            material,
                        },
                    );
                    cells.push(WallCell {
                        center,
                        half,
                        hp: cell_hp,
                        alive: true,
                        collider: Some(col),
                    });
                }
            }
        }
        self.walls.push(DestructibleWall {
            id: wall_id,
            material,
            tint,
            cells,
        });
    }

    pub fn add_prop(
        &mut self,
        world: &mut HybridPhysicsWorld,
        center: Vec3,
        half: Vec3,
        material: MaterialKind,
        tint: Vec3,
        hp: f32,
    ) {
        let id = self.props.len() as u32;
        let col = world.add_static_box(
            center,
            half,
            ColliderTag {
                kind: ColliderKind::DestructibleProp,
                id,
                material,
            },
        );
        self.props.push(DestructibleProp {
            id,
            center,
            half,
            material,
            tint,
            hp,
            alive: true,
            collider: Some(col),
        });
    }

    /// Applies bullet or shrapnel damage to a tagged destructible collider; returns true if destroyed.
    pub fn damage_collider(
        &mut self,
        world: &mut HybridPhysicsWorld,
        tag: ColliderTag,
        damage: f32,
        impulse_dir: Vec3,
    ) -> Option<(Vec3, MaterialKind)> {
        match tag.kind {
            ColliderKind::DestructibleCell => {
                let wall_id = (tag.id >> 16) as usize;
                let cell_idx = (tag.id & 0xFFFF) as usize;
                let wall = self.walls.get_mut(wall_id)?;
                let cell = wall.cells.get_mut(cell_idx)?;
                if !cell.alive {
                    return None;
                }
                cell.hp -= damage;
                if cell.hp <= 0.0 {
                    cell.alive = false;
                    if let Some(ch) = cell.collider.take() {
                        world.remove_collider(ch);
                    }
                    let pos = cell.center;
                    let half = cell.half;
                    let mat = wall.material;
                    let tint = wall.tint;
                    self.spawn_fracture_chunks(world, pos, half, mat, tint, impulse_dir, 4);
                    self.gi_dirty_points.push(pos);
                    self.structure_changed = true;
                    return Some((pos, mat));
                }
            }
            ColliderKind::DestructibleProp => {
                let prop = self.props.get_mut(tag.id as usize)?;
                if !prop.alive {
                    return None;
                }
                prop.hp -= damage;
                if prop.hp <= 0.0 {
                    prop.alive = false;
                    if let Some(ch) = prop.collider.take() {
                        world.remove_collider(ch);
                    }
                    let pos = prop.center;
                    let half = prop.half;
                    let mat = prop.material;
                    let tint = prop.tint;
                    self.spawn_fracture_chunks(world, pos, half, mat, tint, impulse_dir, 6);
                    self.gi_dirty_points.push(pos);
                    self.structure_changed = true;
                    return Some((pos, mat));
                }
            }
            _ => {}
        }
        None
    }

    /// Applies radial explosive destruction across all destructible wall cells and props.
    pub fn apply_explosion(
        &mut self,
        world: &mut HybridPhysicsWorld,
        center: Vec3,
        radius: f32,
        max_dmg: f32,
    ) {
        let mut destroyed = Vec::new();
        for wall in &self.walls {
            for (ci, cell) in wall.cells.iter().enumerate() {
                if !cell.alive {
                    continue;
                }
                let d = cell.center.distance(center);
                if d < radius {
                    let dmg = max_dmg * (1.0 - d / radius);
                    let dir = (cell.center - center).normalize_or_zero();
                    destroyed.push((
                        ColliderTag {
                            kind: ColliderKind::DestructibleCell,
                            id: (wall.id << 16) | (ci as u32),
                            material: wall.material,
                        },
                        dmg,
                        dir,
                    ));
                }
            }
        }
        for prop in &self.props {
            if !prop.alive {
                continue;
            }
            let d = prop.center.distance(center);
            if d < radius {
                let dmg = max_dmg * (1.0 - d / radius);
                let dir = (prop.center - center).normalize_or_zero();
                destroyed.push((
                    ColliderTag {
                        kind: ColliderKind::DestructibleProp,
                        id: prop.id,
                        material: prop.material,
                    },
                    dmg,
                    dir,
                ));
            }
        }
        for (tag, dmg, dir) in destroyed {
            self.damage_collider(world, tag, dmg, dir);
        }

        // Blast holes directly into fine-grained voxel walls & corners
        for vw_idx in 0..self.voxel_walls.len() {
            let dir = (center - self.voxel_walls[vw_idx].origin).normalize_or_zero();
            self.damage_voxel_wall(
                world,
                vw_idx as u32,
                center,
                -dir,
                radius * 0.65,
                max_dmg * 1.4,
                true,
                dir,
            );
        }

        // Break struck pieces off original fracture props
        for fp in &mut self.fracture_props {
            for pi in 0..fp.pieces.len() {
                let wp = fp.world_pos + fp.pieces[pi].local_center;
                let d = wp.distance(center);
                if d < radius {
                    let dmg = max_dmg * (1.0 - d / radius);
                    let dir = (wp - center).normalize_or_zero();
                    fp.damage_piece(world, pi, dmg, dir);
                }
            }
        }

        // Crater or breach live-destructible map batches near the explosion (O(1) AABB check)
        let r_pad = radius + 1.8;
        let r_pad2 = r_pad * r_pad;
        let mut hit_batches: Vec<(u32, Vec3, f32)> = self
            .mesh_batches
            .iter()
            .filter_map(|b| {
                let clamped = center.clamp(b.bmin, b.bmax);
                let d2 = clamped.distance_squared(center);
                if d2 <= r_pad2 {
                    Some((b.id, clamped, d2.sqrt()))
                } else {
                    None
                }
            })
            .collect();
        hit_batches.sort_by(|a, b| a.2.total_cmp(&b.2));
        for (bid, sample_pt, dist) in hit_batches.into_iter().take(18) {
            let dir = (sample_pt - center).normalize_or_zero();
            let push = if dir.length_squared() < 0.1 {
                Vec3::Y
            } else {
                dir
            };
            let eff_radius = (radius - dist * 0.45).clamp(0.45, radius * 0.85);
            let eff_dmg = max_dmg * 1.6 * (1.0 - dist / r_pad).max(0.25);
            self.damage_mesh_batch(world, bid, sample_pt, -push, eff_radius, eff_dmg, 4.5, push);
        }
    }

    /// Surface policy a registered batch fails under, so the impact path reads
    /// the facade's own ballistics instead of the coarse collider tag.
    pub fn mesh_batch_props(&self, batch_id: u32) -> Option<engine_core::SurfaceProps> {
        self.mesh_batches
            .get(batch_id as usize)
            .map(|batch| batch.profile.props)
    }

    /// Applies bullet or blast damage to a ported world mesh batch (surface crater vs thin-wall breach).
    #[allow(clippy::too_many_arguments)]
    pub fn damage_mesh_batch(
        &mut self,
        world: &mut HybridPhysicsWorld,
        batch_id: u32,
        hit_pos: Vec3,
        hit_normal: Vec3,
        radius: f32,
        damage: f32,
        pen_energy: f32,
        impulse_dir: Vec3,
    ) -> Option<BatchImpactResult> {
        let idx = batch_id as usize;
        let res = {
            let batch = self.mesh_batches.get_mut(idx)?;
            batch.apply_impact(
                world,
                hit_pos,
                hit_normal,
                impulse_dir,
                radius,
                damage,
                pen_energy,
            )
        };
        if let Some(batch) = self.mesh_batches.get_mut(idx) {
            // Rebuild collider immediately on a through-breach or glass shatter so bullets pass through right away;
            // defer surface-only crater collider rebuilds to step_debris's per-frame budget.
            if batch.dirty_collider
                && (res.breached || (res.smashed && res.material == MaterialKind::Glass))
            {
                batch.rebuild_collider(world);
            }
        }
        if res.smashed {
            self.structure_changed = true;
            self.gi_dirty_points.push(hit_pos);
        }
        let power_scale = (damage / 34.0).clamp(0.45, 1.85);
        if !res.debris_shards.is_empty() {
            let is_thin_or_plate = matches!(
                res.material,
                MaterialKind::Glass | MaterialKind::Metal | MaterialKind::LedScreen
            );
            let vel_boost = if res.breached { 1.45 } else { 0.90 } * power_scale.clamp(0.6, 1.8);
            let max_shards = match res.material {
                MaterialKind::Metal if !res.breached => 3,
                MaterialKind::Metal => 6,
                MaterialKind::Glass | MaterialKind::LedScreen => 12,
                _ => if res.breached { 10 } else { 6 },
            };
            for (idx, &(shard_pos, shard_ext)) in
                res.debris_shards.iter().take(max_shards).enumerate()
            {
                let r_size = self.next_f32();
                let r_aspect = self.next_f32();
                let half = if is_thin_or_plate {
                    match idx % 3 {
                        // Wide flat panel / pane shard
                        0 => Vec3::new(
                            shard_ext * (1.1 + r_size * 0.7),
                            (shard_ext * 0.16).max(0.015),
                            shard_ext * (0.85 + r_aspect * 0.6),
                        ),
                        // Long narrow mullion / frame strip
                        1 => Vec3::new(
                            shard_ext * (1.5 + r_size * 0.8),
                            (shard_ext * 0.24).max(0.02),
                            (shard_ext * 0.28).max(0.025),
                        ),
                        // Small splinter / chip
                        _ => Vec3::new(
                            shard_ext * (0.40 + r_size * 0.35),
                            (shard_ext * 0.14).max(0.012),
                            shard_ext * (0.35 + r_aspect * 0.35),
                        ),
                    }
                } else {
                    match idx % 4 {
                        // Heavy masonry / concrete chunk
                        0 => Vec3::splat(shard_ext)
                            * Vec3::new(
                                1.15 + r_size * 0.75,
                                0.70 + r_aspect * 0.55,
                                1.05 + self.next_f32() * 0.65,
                            ),
                        // Long rebar / beam / stone lintel
                        1 => Vec3::splat(shard_ext)
                            * Vec3::new(
                                1.75 + r_size * 0.85,
                                0.26 + r_aspect * 0.14,
                                0.30 + self.next_f32() * 0.16,
                            ),
                        // Flat spall / cladding slab
                        2 => Vec3::splat(shard_ext)
                            * Vec3::new(
                                1.25 + r_size * 0.55,
                                0.18 + r_aspect * 0.10,
                                1.05 + self.next_f32() * 0.50,
                            ),
                        // Fine gravel / brick chip
                        _ => Vec3::splat(shard_ext)
                            * Vec3::new(
                                0.38 + r_size * 0.30,
                                0.30 + r_aspect * 0.25,
                                0.38 + self.next_f32() * 0.30,
                            ),
                    }
                };
                let spread = Vec3::new(
                    (self.next_f32() - 0.5) * 5.6,
                    1.0 + self.next_f32() * 3.0,
                    (self.next_f32() - 0.5) * 5.6,
                );
                let vel = (hit_normal * (2.6 + self.next_f32() * 2.6) + impulse_dir * 2.6 + spread)
                    * vel_boost;
                let rot = Vec3::new(
                    self.next_f32() * 6.28,
                    self.next_f32() * 6.28,
                    self.next_f32() * 6.28,
                );
                let angvel = Vec3::new(
                    (self.next_f32() - 0.5) * 20.0,
                    (self.next_f32() - 0.5) * 20.0,
                    (self.next_f32() - 0.5) * 20.0,
                );
                let (body, _) = world.add_dynamic_box_oriented(
                    shard_pos + hit_normal * 0.08,
                    half,
                    vel.clamp_length_max(14.0),
                    rot,
                    angvel,
                    0.32,
                    ColliderTag {
                        kind: ColliderKind::DynamicDebris,
                        id: 0,
                        material: res.material,
                    },
                );
                let shard_variant = self.pick_shard_variant(res.material, is_thin_or_plate);
                let ttl = 6.0 + self.next_f32() * 5.0;
                self.push_debris(
                    world,
                    DebrisChunk {
                        body,
                        half,
                        material: res.material,
                        material_id: res.mat_id,
                        shard_variant,
                        tint: res.tint,
                        ttl,
                    },
                );
            }
        } else {
            let chip_count = match res.material {
                MaterialKind::Metal => 1,
                MaterialKind::Glass | MaterialKind::LedScreen => {
                    if res.breached {
                        8
                    } else {
                        3
                    }
                }
                MaterialKind::Sand => 5,
                MaterialKind::Wood => {
                    if res.breached {
                        6
                    } else {
                        3
                    }
                }
                _ => {
                    if res.breached {
                        7
                    } else {
                        3
                    }
                }
            };
            self.spawn_surface_chips(
                world,
                hit_pos,
                hit_normal,
                res.material,
                res.mat_id,
                res.tint,
                chip_count,
                power_scale * if res.breached { 1.3 } else { 0.8 },
            );
        }
        Some(res)
    }

    /// Carves a bullet/blast cavity in a VoxelWall and spawns surface chips or full tile/rubble shards scaled by weapon power.
    #[allow(clippy::too_many_arguments)]
    pub fn damage_voxel_wall(
        &mut self,
        world: &mut HybridPhysicsWorld,
        wall_id: u32,
        hit_pos: Vec3,
        hit_normal: Vec3,
        radius: f32,
        damage: f32,
        deep_breach: bool,
        impulse_dir: Vec3,
    ) -> Option<MaterialKind> {
        let vw = self.voxel_walls.get_mut(wall_id as usize)?;
        let carve_center = hit_pos - hit_normal * (vw.cell_size.min_element() * 0.35);
        let removed = vw.carve_sphere(carve_center, radius, damage, deep_breach);
        let is_thin = vw.thin_integrity.is_some();
        let outer_mat = vw.outer_mat;
        let outer_mat_id = vw.outer_mat_id;
        let core_mat_id = vw.core_mat_id;
        let tint = vw.tint;
        let power_scale = (damage / 32.0).clamp(0.45, 1.85);
        if removed.is_empty() {
            // Even when a weak weapon hasn't breached the voxel yet, shatter tiny surface debris chips!
            self.spawn_surface_chips(
                world,
                hit_pos,
                hit_normal,
                outer_mat,
                outer_mat_id,
                tint,
                2,
                power_scale * 0.7,
            );
            return None;
        }
        if vw.dirty_collider {
            vw.rebuild_collider(world);
        }
        self.structure_changed = true;
        self.gi_dirty_points.push(hit_pos);

        let first_mat = removed[0].1;
        let max_spawn = if is_thin && removed.len() > 8 {
            14
        } else if damage > 80.0 {
            10
        } else {
            5
        };
        let stride = (removed.len() / max_spawn).max(1);
        for (pos, mat, is_outer) in removed.into_iter().step_by(stride).take(max_spawn) {
            let is_tile = is_outer && (mat == MaterialKind::Stone || mat == MaterialKind::Concrete);
            let r_scale = (0.65 + self.next_f32() * 0.75) * power_scale;
            let half = if is_tile {
                Vec3::new(0.11 * r_scale, 0.026 * power_scale.min(1.2), 0.09 * r_scale)
            } else if is_thin {
                Vec3::new(0.10 * r_scale, 0.08 * r_scale, 0.03)
            } else if mat == MaterialKind::Wood {
                Vec3::new(0.14 * r_scale, 0.04 * r_scale, 0.05 * r_scale)
            } else {
                Vec3::new(
                    0.075 * r_scale * (0.7 + self.next_f32() * 0.6),
                    0.065 * r_scale * (0.7 + self.next_f32() * 0.6),
                    0.075 * r_scale * (0.7 + self.next_f32() * 0.6),
                )
            };
            let spread = Vec3::new(
                (self.next_f32() - 0.5) * 5.2,
                0.8 + self.next_f32() * 3.0,
                (self.next_f32() - 0.5) * 5.2,
            );
            let vel = if is_tile {
                hit_normal * (1.4 + self.next_f32() * 1.8)
                    + spread * 0.55
                    + Vec3::Y * (0.4 + self.next_f32() * 1.2)
            } else {
                (hit_normal * (2.6 + self.next_f32() * 2.4 + power_scale)
                    + impulse_dir * 2.0
                    + spread)
                    .clamp_length_max(14.0)
            };
            let rot = Vec3::new(
                self.next_f32() * 6.28,
                self.next_f32() * 6.28,
                self.next_f32() * 6.28,
            );
            let angvel = Vec3::new(
                (self.next_f32() - 0.5) * 14.0,
                (self.next_f32() - 0.5) * 14.0,
                (self.next_f32() - 0.5) * 14.0,
            );
            let (body, _) = world.add_dynamic_box_oriented(
                pos + hit_normal * 0.10,
                half,
                vel,
                rot,
                angvel,
                if is_tile { 0.20 } else { 0.36 },
                ColliderTag {
                    kind: ColliderKind::DynamicDebris,
                    id: 0,
                    material: mat,
                },
            );
            let shard_variant = self.pick_shard_variant(mat, is_tile || is_thin);
            self.push_debris(
                world,
                DebrisChunk {
                    body,
                    half,
                    material: mat,
                    material_id: if is_outer { outer_mat_id } else { core_mat_id },
                    shard_variant,
                    tint,
                    ttl: 7.5,
                },
            );
        }
        Some(first_mat)
    }

    pub fn damage_fracture_piece(
        &mut self,
        world: &mut HybridPhysicsWorld,
        packed_id: u32,
        hit_pos: Vec3,
        hit_normal: Vec3,
        damage: f32,
        impulse_dir: Vec3,
    ) -> bool {
        let prop_id = (packed_id >> 16) as usize;
        let piece_idx = (packed_id & 0xFFFF) as usize;
        let Some(fp) = self.fracture_props.get_mut(prop_id) else {
            return false;
        };
        let mat = fp.material;
        let mat_id = fp.material_id;
        let tint = fp.tint;
        let power_scale = (damage / 32.0).clamp(0.45, 1.85);
        let target_idx = if !fp.fractured || piece_idx >= fp.pieces.len() {
            if fp.intact_hp <= damage {
                fp.activate_fracture(world, hit_pos)
            } else {
                0
            }
        } else {
            piece_idx
        };
        if fp.damage_piece(world, target_idx, damage, impulse_dir) {
            self.structure_changed = true;
            if let Some(p) = fp.pieces.get(target_idx) {
                self.gi_dirty_points.push(fp.world_pos + p.local_center);
            }
            self.spawn_surface_chips(
                world,
                hit_pos,
                hit_normal,
                mat,
                mat_id,
                tint,
                3,
                power_scale,
            );
            return true;
        }
        // Weak/first shot only shatters surface and drops small debris instead of breaking the whole piece!
        self.spawn_surface_chips(
            world,
            hit_pos,
            hit_normal,
            mat,
            mat_id,
            tint,
            2,
            power_scale * 0.65,
        );
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_surface_chips(
        &mut self,
        world: &mut HybridPhysicsWorld,
        hit_pos: Vec3,
        hit_normal: Vec3,
        material: MaterialKind,
        material_id: usize,
        tint: Vec3,
        count: usize,
        scale: f32,
    ) {
        for _ in 0..count {
            let rx = 0.65 + self.next_f32() * 0.7;
            let rz = 0.65 + self.next_f32() * 0.7;
            let half = Vec3::new(0.052 * rx, 0.022, 0.042 * rz) * scale.clamp(0.4, 1.8);
            let spread = Vec3::new(
                (self.next_f32() - 0.5) * 4.4,
                0.8 + self.next_f32() * 2.2,
                (self.next_f32() - 0.5) * 4.4,
            );
            let vel = (hit_normal * (2.4 + self.next_f32() * 2.0) + spread).clamp_length_max(9.0);
            let rot = Vec3::new(
                self.next_f32() * 6.28,
                self.next_f32() * 6.28,
                self.next_f32() * 6.28,
            );
            let angvel = Vec3::new(
                (self.next_f32() - 0.5) * 16.0,
                (self.next_f32() - 0.5) * 16.0,
                (self.next_f32() - 0.5) * 16.0,
            );
            let (body, _) = world.add_dynamic_box_oriented(
                hit_pos + hit_normal * 0.09,
                half,
                vel,
                rot,
                angvel,
                0.3,
                ColliderTag {
                    kind: ColliderKind::DynamicDebris,
                    id: 0,
                    material,
                },
            );
            let shard_variant = self.pick_shard_variant(material, true);
            self.push_debris(
                world,
                DebrisChunk {
                    body,
                    half,
                    material,
                    material_id,
                    shard_variant,
                    tint,
                    ttl: 6.0,
                },
            );
        }
    }

    fn spawn_fracture_chunks(
        &mut self,
        world: &mut HybridPhysicsWorld,
        center: Vec3,
        half: Vec3,
        material: MaterialKind,
        tint: Vec3,
        dir: Vec3,
        count: usize,
    ) {
        for i in 0..count {
            let angle = i as f32 * std::f32::consts::TAU / count as f32 + self.next_f32() * 0.5;
            let offset = Vec3::new(angle.cos(), 0.3 + self.next_f32() * 0.6, angle.sin()) * 0.28;
            let vel = (dir * (4.2 + self.next_f32() * 2.5)
                + offset * 9.0
                + Vec3::Y * (2.6 + self.next_f32() * 2.4))
                .clamp_length_max(13.5);
            let scale = match i % 4 {
                0 => Vec3::new(0.55, 0.38, 0.48),
                1 => Vec3::new(0.68, 0.14, 0.22),
                2 => Vec3::new(0.45, 0.12, 0.42),
                _ => Vec3::new(0.22, 0.18, 0.24),
            };
            let chunk_half = (half * scale).max(Vec3::splat(0.05));
            let rot = Vec3::new(
                self.next_f32() * 6.28,
                self.next_f32() * 6.28,
                self.next_f32() * 6.28,
            );
            let angvel = Vec3::new(
                (self.next_f32() - 0.5) * 18.0,
                (self.next_f32() - 0.5) * 18.0,
                (self.next_f32() - 0.5) * 18.0,
            );
            let (body, _) = world.add_dynamic_box_oriented(
                center + offset,
                chunk_half,
                vel,
                rot,
                angvel,
                0.35,
                ColliderTag {
                    kind: ColliderKind::DynamicDebris,
                    id: 0,
                    material,
                },
            );
            let shard_variant = (self.next_f32() * 18.0) as usize % 18;
            let ttl = 6.5 + self.next_f32() * 3.5;
            self.push_debris(
                world,
                DebrisChunk {
                    body,
                    half: chunk_half,
                    material,
                    material_id: 0,
                    shard_variant,
                    tint,
                    ttl,
                },
            );
        }
    }

    /// Spawns a single robotic/body debris chunk (e.g. severed limb or shattered robot part)
    /// that simulates with rigid-body physics and fades out after `ttl` seconds.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_robot_debris(
        &mut self,
        world: &mut HybridPhysicsWorld,
        pos: Vec3,
        half: Vec3,
        vel: Vec3,
        material_id: usize,
        tint: Vec3,
        ttl: f32,
    ) {
        let (body, _) = world.add_dynamic_box(
            pos,
            half,
            vel,
            0.35,
            ColliderTag {
                kind: ColliderKind::DynamicDebris,
                id: 0,
                material: MaterialKind::Metal,
            },
        );
        self.rng_state ^= self.rng_state << 13;
        self.rng_state ^= self.rng_state >> 7;
        self.rng_state ^= self.rng_state << 17;
        let variant = (self.rng_state as usize) % 18;
        self.push_debris(
            world,
            DebrisChunk {
                body,
                half,
                material: MaterialKind::Metal,
                material_id,
                shard_variant: variant,
                tint,
                ttl,
            },
        );
    }

    /// Spawns a burst of physical vehicle wreckage debris (charred panels,
    /// hood/door plates, wheel/chassis shards) on vehicle explosion.
    pub fn spawn_vehicle_debris(
        &mut self,
        world: &mut HybridPhysicsWorld,
        center: Vec3,
        radius: f32,
    ) {
        let count = 14usize;
        let base_speed = (radius * 1.35).clamp(7.0, 16.0);
        for i in 0..count {
            self.rng_state ^= self.rng_state << 13;
            self.rng_state ^= self.rng_state >> 7;
            self.rng_state ^= self.rng_state << 17;
            let r1 = (self.rng_state & 0xFFFF) as f32 / 65535.0;
            let r2 = ((self.rng_state >> 16) & 0xFFFF) as f32 / 65535.0;
            let angle = (i as f32 / count as f32) * std::f32::consts::TAU + r1 * 0.45;
            let speed = base_speed * (0.55 + r2 * 0.75);
            let up = 5.5 + r1 * 7.5;
            let vel = Vec3::new(angle.cos() * speed, up, angle.sin() * speed);
            let offset = Vec3::new(angle.cos() * 0.65, 0.35 + r2 * 0.5, angle.sin() * 0.65);

            let (half, tint, mat) = match i % 5 {
                // Large charred hood/door panel
                0 => (
                    Vec3::new(0.32 + r1 * 0.16, 0.035, 0.36 + r2 * 0.14),
                    Vec3::new(0.14, 0.14, 0.15),
                    MaterialKind::Metal,
                ),
                // Police white/silver body plate
                1 => (
                    Vec3::new(0.20 + r2 * 0.10, 0.035, 0.22 + r1 * 0.10),
                    Vec3::new(0.55, 0.56, 0.58),
                    MaterialKind::Metal,
                ),
                // Wheel/tyre rubber chunk
                2 => (
                    Vec3::new(0.18, 0.18, 0.11),
                    Vec3::new(0.09, 0.09, 0.10),
                    MaterialKind::Metal,
                ),
                // Long bumper / trim bar
                3 => (
                    Vec3::new(0.34, 0.05, 0.07),
                    Vec3::new(0.24, 0.15, 0.11),
                    MaterialKind::Metal,
                ),
                // Small shattered cabin glass / lightbar shard
                _ => (
                    Vec3::new(0.09 + r1 * 0.06, 0.015, 0.09 + r2 * 0.06),
                    Vec3::new(0.75, 0.85, 0.92),
                    MaterialKind::Glass,
                ),
            };

            let rot = Vec3::new(r1 * 6.28, r2 * 6.28, (r1 + r2) * 3.14);
            let angvel = Vec3::new((r1 - 0.5) * 18.0, (r2 - 0.5) * 18.0, (r1 - 0.5) * 18.0);
            let (body, _) = world.add_dynamic_box_oriented(
                center + offset,
                half,
                vel,
                rot,
                angvel,
                0.45,
                ColliderTag {
                    kind: ColliderKind::DynamicDebris,
                    id: 0,
                    material: mat,
                },
            );
            self.push_debris(
                world,
                DebrisChunk {
                    body,
                    half,
                    material: mat,
                    material_id: 0,
                    shard_variant: (self.rng_state as usize) % 18,
                    tint,
                    ttl: 10.0 + r1 * 4.0,
                },
            );
        }
    }

    /// Spawns physical car material fragments (glass shards, painted trim,
    /// bumper/metal flakes) when bullets strike a vehicle hull.
    pub fn spawn_vehicle_hit_debris(
        &mut self,
        world: &mut HybridPhysicsWorld,
        hit_pos: Vec3,
        hit_normal: Vec3,
        damage: f32,
    ) {
        let count = if damage >= 45.0 { 5 } else { 3 };
        for i in 0..count {
            let r1 = self.next_f32();
            let r2 = self.next_f32();
            let spread = Vec3::new((r1 - 0.5) * 3.6, 0.8 + r2 * 2.2, (self.next_f32() - 0.5) * 3.6);
            let vel = (hit_normal * (2.2 + r1 * 2.4) + spread).clamp_length_max(9.0);
            let (half, tint, material) = match i % 3 {
                // Cabin glass / headlamp shard
                0 => (
                    Vec3::new(0.05 + r1 * 0.05, 0.012, 0.05 + r2 * 0.05),
                    Vec3::new(0.74, 0.84, 0.92),
                    MaterialKind::Glass,
                ),
                // Painted body/door trim strip
                1 => (
                    Vec3::new(0.11 + r1 * 0.08, 0.018, 0.05 + r2 * 0.04),
                    Vec3::new(0.68, 0.70, 0.74),
                    MaterialKind::Metal,
                ),
                // Dark bumper / chassis flake
                _ => (
                    Vec3::new(0.07 + r2 * 0.06, 0.022, 0.06 + r1 * 0.05),
                    Vec3::new(0.14, 0.14, 0.16),
                    MaterialKind::Metal,
                ),
            };
            let rot = Vec3::new(r1 * 6.28, r2 * 6.28, (r1 + r2) * 3.14);
            let angvel = Vec3::new((r1 - 0.5) * 20.0, (r2 - 0.5) * 20.0, (r1 - 0.5) * 20.0);
            let (body, _) = world.add_dynamic_box_oriented(
                hit_pos + hit_normal * 0.08,
                half,
                vel,
                rot,
                angvel,
                0.35,
                ColliderTag {
                    kind: ColliderKind::DynamicDebris,
                    id: 0,
                    material,
                },
            );
            self.push_debris(
                world,
                DebrisChunk {
                    body,
                    half,
                    material,
                    material_id: 0,
                    shard_variant: (self.rng_state as usize) % 18,
                    tint,
                    ttl: 6.5 + r2 * 3.0,
                },
            );
        }
    }

    fn push_debris(&mut self, world: &mut HybridPhysicsWorld, chunk: DebrisChunk) {
        let cap = self.debris_cap.clamp(1, MAX_DEBRIS_CHUNKS);
        while self.debris.len() >= cap {
            if let Some((oldest_idx, _)) = self
                .debris
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.ttl.total_cmp(&b.ttl))
            {
                let removed = self.debris.swap_remove(oldest_idx);
                world.remove_body(removed.body);
            } else {
                break;
            }
        }
        self.debris.push(chunk);
    }

    pub fn step_debris(&mut self, world: &mut HybridPhysicsWorld, dt: f32) {
        for fp in &mut self.fracture_props {
            fp.step(world, dt);
        }
        let mut i = 0;
        while i < self.debris.len() {
            self.debris[i].ttl -= dt;
            if self.debris[i].ttl <= 0.0 {
                let removed = self.debris.swap_remove(i);
                world.remove_body(removed.body);
            } else {
                i += 1;
            }
        }
        // Flush at most 3 dirty mesh collider rebuilds per physics tick to prevent frame hitches
        let mut rebuilt = 0usize;
        for mb in &mut self.mesh_batches {
            if mb.dirty_collider {
                mb.rebuild_collider(world);
                rebuilt += 1;
                if rebuilt >= 3 {
                    break;
                }
            }
        }
    }

    pub fn append_active_aabbs(&self, out: &mut Vec<Aabb>) {
        for wall in &self.walls {
            for cell in &wall.cells {
                if cell.alive {
                    out.push(Aabb::from_center_half(cell.center, cell.half));
                }
            }
        }
        for prop in &self.props {
            if prop.alive {
                out.push(Aabb::from_center_half(prop.center, prop.half));
            }
        }
        for vw in &self.voxel_walls {
            vw.append_aabbs(out);
        }
    }

    pub fn debris_transforms(&self, world: &HybridPhysicsWorld) -> Vec<(Mat4, Vec3, usize, usize)> {
        self.debris
            .iter()
            .filter_map(|d| {
                let (_, mat) = world.body_transform(d.body)?;
                let fade = (d.ttl / 1.2).clamp(0.0, 1.0);
                Some((
                    mat * Mat4::from_scale(d.half * 3.0 * fade),
                    d.tint,
                    d.material_id,
                    d.shard_variant,
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_destruction::{BatchVert, DemolitionProfile};
    use crate::raycast::cast_ray;

    /// A 6 x 4 m single-surface facade shell registered under an explicit
    /// policy, the way the CBD registers a massing wall.
    fn facade_shell(
        material: MaterialKind,
        threshold: f32,
        effect_radius: f32,
    ) -> (HybridPhysicsWorld, DestructionSystem, u32) {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let mut dest = DestructionSystem::new();
        let quad = |x: f32, y: f32, u: f32, v: f32| BatchVert {
            pos: [x, y, 0.0],
            normal: [0.0, 0.0, -1.0],
            uv: [u, v],
            tangent: [1.0, 0.0, 0.0, 1.0],
        };
        let verts = vec![
            quad(-3.0, 0.0, 0.0, 0.0),
            quad(3.0, 0.0, 1.0, 0.0),
            quad(3.0, 4.0, 1.0, 1.0),
            quad(-3.0, 4.0, 0.0, 1.0),
        ];
        let indices = vec![0, 2, 1, 0, 3, 2];
        let profile = DemolitionProfile::from_material(material)
            .with_threshold(threshold)
            .with_effect_radius(effect_radius)
            .thin_shell();
        let id = dest.mesh_batches.len() as u32;
        dest.mesh_batches.push(DestructibleBatch::new_with_profile(
            &mut world,
            id,
            profile,
            7,
            42,
            Vec3::ONE,
            0.0,
            verts,
            indices,
        ));
        world.step();
        (world, dest, id)
    }

    fn burst(
        dest: &mut DestructionSystem,
        world: &mut HybridPhysicsWorld,
        id: u32,
        rounds: usize,
    ) -> BatchImpactResult {
        let mut last = None;
        for _ in 0..rounds {
            last = dest.damage_mesh_batch(
                world,
                id,
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
                0.065,
                12.5,
                2.6,
                Vec3::Z,
            );
        }
        last.expect("registered batch")
    }

    #[test]
    fn glass_facade_shell_opens_on_the_first_round() {
        let (mut world, mut dest, id) = facade_shell(MaterialKind::Glass, 6.0, 0.0);
        let hit = cast_ray(&world, Vec3::new(0.0, 2.0, -4.0), Vec3::Z, 20.0, true)
            .expect("shell collider was registered");
        assert_eq!(hit.tag.kind, ColliderKind::DestructibleWorldBatch);
        assert_eq!(hit.tag.id, id);
        let res = dest
            .damage_mesh_batch(
                &mut world,
                id,
                hit.pos,
                hit.normal,
                0.065,
                12.5,
                2.6,
                Vec3::Z,
            )
            .expect("batch");
        assert!(res.breached, "a glass curtain wall pops on one round");
        assert!(dest.mesh_batches[id as usize].has_hole);
        assert!(
            !dest.debris.is_empty(),
            "breaking the facade must spawn shards"
        );
        world.step();
        assert!(
            cast_ray(&world, Vec3::new(0.0, 2.0, -4.0), Vec3::Z, 20.0, true).is_none(),
            "the breached pane must stop blocking the lane"
        );
    }

    #[test]
    fn concrete_facade_shell_spalls_then_opens() {
        let (mut world, mut dest, id) = facade_shell(MaterialKind::Concrete, 95.0, 0.13);
        let first = burst(&mut dest, &mut world, id, 1);
        assert!(!first.breached, "one rifle round cannot open concrete");
        let five = burst(&mut dest, &mut world, id, 4);
        assert!(!five.breached, "concrete opens only after sustained fire");
        assert!(five.smashed, "the surface must spall before it opens");
        let twelve = burst(&mut dest, &mut world, id, 8);
        assert!(
            twelve.breached,
            "sustained fire must open the concrete shell"
        );
    }

    #[test]
    fn facade_policy_overrides_the_collider_tag_ballistics() {
        let (_world, dest, id) = facade_shell(MaterialKind::Glass, 6.0, 0.0);
        let props = dest.mesh_batch_props(id).expect("registered batch");
        assert_eq!(props.kind, MaterialKind::Glass);
        assert_eq!(props.style, engine_core::SurfaceDamageStyle::Shatter);
        assert!(props.destructible);
    }

    #[test]
    fn wall_breach_removes_collider_and_marks_gi_dirty() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let mut dest = DestructionSystem::new();
        dest.add_wall(
            &mut world,
            Vec3::new(-0.5, 0.0, -0.5),
            Vec3::ONE,
            [1, 1, 1],
            MaterialKind::Wood,
            Vec3::ONE,
            50.0,
        );
        world.step();

        let hit = cast_ray(&world, Vec3::new(0.0, 0.5, -5.0), Vec3::Z, 10.0, true)
            .expect("should hit wall cell before destruction");
        let broke = dest.damage_collider(&mut world, hit.tag, 60.0, Vec3::Z);
        assert!(broke.is_some());
        assert!(dest.structure_changed);
        assert_eq!(dest.gi_dirty_points.len(), 1);

        world.step();
        let after = cast_ray(&world, Vec3::new(0.0, 0.5, -5.0), Vec3::Z, 10.0, true);
        assert!(
            after.is_none(),
            "breached wall cell collider should be removed"
        );
    }
}
