use glam::{Mat4, Vec3};
use rapier3d::prelude::{ColliderHandle, RigidBodyHandle};
use engine_core::MaterialKind;
use crate::world::{ColliderKind, ColliderTag, HybridPhysicsWorld};

pub struct FracturePiece {
    pub local_center: Vec3,
    pub half: Vec3,
    pub mesh_id: usize,
    pub hp: f32,
    pub static_col: Option<ColliderHandle>,
    pub dynamic_body: Option<RigidBodyHandle>,
    pub ttl: f32,
}

/// An object composed directly of sliced pieces of its original model mesh.
/// Stays as a single whole mesh + collider until first structural break, then splits into pieces.
pub struct FractureProp {
    pub id: u32,
    pub world_pos: Vec3,
    pub material: MaterialKind,
    pub material_id: usize,
    pub tint: Vec3,
    pub snow_weight: f32,
    pub intact_mesh_id: Option<usize>,
    pub intact_half: Vec3,
    pub intact_hp: f32,
    pub intact_col: Option<ColliderHandle>,
    pub fractured: bool,
    pub pieces: Vec<FracturePiece>,
}

impl FractureProp {
    pub fn new(
        world: &mut HybridPhysicsWorld,
        id: u32,
        world_pos: Vec3,
        material: MaterialKind,
        material_id: usize,
        tint: Vec3,
        snow_weight: f32,
        piece_defs: Vec<(usize, Vec3, Vec3, f32)>, // (mesh_id, local_center, half, hp)
    ) -> Self {
        let mut pieces = Vec::with_capacity(piece_defs.len());
        for (pi, (mesh_id, local_center, half, hp)) in piece_defs.into_iter().enumerate() {
            let packed = (id << 16) | (pi as u32 & 0xFFFF);
            let col = world.add_static_box(
                world_pos + local_center,
                half,
                ColliderTag {
                    kind: ColliderKind::FracturePiece,
                    id: packed,
                    material,
                },
            );
            pieces.push(FracturePiece {
                local_center,
                half,
                mesh_id,
                hp,
                static_col: Some(col),
                dynamic_body: None,
                ttl: 7.0,
            });
        }
        Self {
            id,
            world_pos,
            material,
            material_id,
            tint,
            snow_weight,
            intact_mesh_id: None,
            intact_half: Vec3::splat(0.5),
            intact_hp: 0.0,
            intact_col: None,
            fractured: true,
            pieces,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_whole(
        world: &mut HybridPhysicsWorld,
        id: u32,
        world_pos: Vec3,
        material: MaterialKind,
        material_id: usize,
        tint: Vec3,
        snow_weight: f32,
        intact_mesh_id: usize,
        intact_half: Vec3,
        intact_hp: f32,
        piece_defs: Vec<(usize, Vec3, Vec3, f32)>,
    ) -> Self {
        let packed = (id << 16) | 0xFFFF;
        let col = world.add_static_box(
            world_pos,
            intact_half,
            ColliderTag {
                kind: ColliderKind::FracturePiece,
                id: packed,
                material,
            },
        );
        let pieces = piece_defs
            .into_iter()
            .map(|(mesh_id, local_center, half, hp)| FracturePiece {
                local_center,
                half,
                mesh_id,
                hp,
                static_col: None,
                dynamic_body: None,
                ttl: 7.0,
            })
            .collect();
        Self {
            id,
            world_pos,
            material,
            material_id,
            tint,
            snow_weight,
            intact_mesh_id: Some(intact_mesh_id),
            intact_half,
            intact_hp,
            intact_col: Some(col),
            fractured: false,
            pieces,
        }
    }

    pub fn activate_fracture(&mut self, world: &mut HybridPhysicsWorld, hit_pos: Vec3) -> usize {
        if self.fractured {
            return 0;
        }
        self.fractured = true;
        if let Some(ch) = self.intact_col.take() {
            world.remove_collider(ch);
        }
        let mut best_idx = 0usize;
        let mut best_d2 = f32::MAX;
        for (pi, p) in self.pieces.iter_mut().enumerate() {
            let packed = (self.id << 16) | (pi as u32 & 0xFFFF);
            let wp = self.world_pos + p.local_center;
            let d2 = wp.distance_squared(hit_pos);
            if d2 < best_d2 {
                best_d2 = d2;
                best_idx = pi;
            }
            p.static_col = Some(world.add_static_box(
                wp,
                p.half,
                ColliderTag {
                    kind: ColliderKind::FracturePiece,
                    id: packed,
                    material: self.material,
                },
            ));
        }
        best_idx
    }

    /// Damages a specific piece of the original model; when HP <= 0 it detaches as a dynamic rigid body.
    pub fn damage_piece(
        &mut self,
        world: &mut HybridPhysicsWorld,
        piece_idx: usize,
        damage: f32,
        impulse_dir: Vec3,
    ) -> bool {
        if !self.fractured {
            self.intact_hp -= damage;
            if self.intact_hp > 0.0 {
                return false;
            }
            let first = self.activate_fracture(world, self.world_pos);
            let target = if piece_idx < self.pieces.len() { piece_idx } else { first };
            self.detach_piece(world, target, impulse_dir);
            return true;
        }
        let Some(p) = self.pieces.get_mut(piece_idx) else { return false };
        if p.static_col.is_none() {
            return false;
        }
        p.hp -= damage;
        if p.hp <= 0.0 {
            self.detach_piece(world, piece_idx, impulse_dir);
            // Collapse any upper pieces that are no longer supported by a grounded piece beneath them
            let min_y = self
                .pieces
                .iter()
                .map(|x| x.local_center.y)
                .fold(f32::MAX, f32::min);
            for ui in 0..self.pieces.len() {
                if self.pieces[ui].static_col.is_none() {
                    continue;
                }
                let uc = self.pieces[ui].local_center;
                if uc.y <= min_y + 0.35 {
                    continue;
                }
                let has_support = self.pieces.iter().enumerate().any(|(si, sp)| {
                    si != ui
                        && sp.static_col.is_some()
                        && sp.local_center.y < uc.y - 0.05
                        && (sp.local_center.x - uc.x).abs() < 0.75
                        && (sp.local_center.z - uc.z).abs() < 0.75
                });
                if !has_support {
                    self.detach_piece(world, ui, Vec3::Y * 0.2);
                }
            }
            return true;
        }
        false
    }

    fn detach_piece(&mut self, world: &mut HybridPhysicsWorld, piece_idx: usize, impulse_dir: Vec3) {
        let Some(p) = self.pieces.get_mut(piece_idx) else { return };
        if let Some(ch) = p.static_col.take() {
            world.remove_collider(ch);
        }
        let pos = self.world_pos + p.local_center;
        let vel = (impulse_dir * 6.5 + Vec3::Y * 3.0).clamp_length_max(12.0);
        let (rb, _) = world.add_dynamic_box(
            pos,
            p.half,
            vel,
            0.35,
            ColliderTag {
                kind: ColliderKind::DynamicDebris,
                id: 0,
                material: self.material,
            },
        );
        p.dynamic_body = Some(rb);
    }

    pub fn step(&mut self, world: &mut HybridPhysicsWorld, dt: f32) {
        for p in &mut self.pieces {
            if let Some(rb) = p.dynamic_body {
                p.ttl -= dt;
                if p.ttl <= 0.0 {
                    p.dynamic_body = None;
                    world.remove_body(rb);
                }
            }
        }
    }

    pub fn piece_draws(&self, world: &HybridPhysicsWorld) -> Vec<(usize, usize, Mat4, Vec3, f32)> {
        if !self.fractured {
            if let Some(mid) = self.intact_mesh_id {
                return vec![(
                    mid,
                    self.material_id,
                    Mat4::from_translation(self.world_pos),
                    self.tint,
                    self.snow_weight,
                )];
            }
        }
        let mut out = Vec::new();
        for p in &self.pieces {
            if p.static_col.is_some() {
                let m = Mat4::from_translation(self.world_pos + p.local_center);
                out.push((p.mesh_id, self.material_id, m, self.tint, self.snow_weight));
            } else if let Some(rb) = p.dynamic_body {
                if let Some((_, m)) = world.body_transform(rb) {
                    let fade = (p.ttl / 1.2).clamp(0.0, 1.0);
                    out.push((p.mesh_id, self.material_id, m * Mat4::from_scale(Vec3::splat(fade)), self.tint, 0.0));
                }
            }
        }
        out
    }
}
