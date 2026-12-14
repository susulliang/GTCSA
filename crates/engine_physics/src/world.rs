use glam::{Mat4, Quat, Vec3};
use rapier3d::prelude::*;
use engine_core::MaterialKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColliderKind {
    StaticWorld = 1,
    DestructibleCell = 2,
    DestructibleProp = 3,
    DynamicDebris = 4,
    BotBody = 5,
    BotHead = 6,
    VoxelWall = 7,
    FracturePiece = 8,
    DestructibleWorldBatch = 9,
}

#[derive(Clone, Copy, Debug)]
pub struct ColliderTag {
    pub kind: ColliderKind,
    pub id: u32,
    pub material: MaterialKind,
}

impl ColliderTag {
    pub fn pack(self) -> u128 {
        ((self.kind as u128) << 64) | ((self.material as u128) << 32) | (self.id as u128)
    }

    pub fn unpack(raw: u128) -> Self {
        let kind_num = ((raw >> 64) & 0xFF) as u8;
        let mat_num = ((raw >> 32) & 0xFF) as u8;
        let id = (raw & 0xFFFF_FFFF) as u32;
        let kind = match kind_num {
            2 => ColliderKind::DestructibleCell,
            3 => ColliderKind::DestructibleProp,
            4 => ColliderKind::DynamicDebris,
            5 => ColliderKind::BotBody,
            6 => ColliderKind::BotHead,
            7 => ColliderKind::VoxelWall,
            8 => ColliderKind::FracturePiece,
            9 => ColliderKind::DestructibleWorldBatch,
            _ => ColliderKind::StaticWorld,
        };
        let material = match mat_num {
            0 => MaterialKind::Snow,
            1 => MaterialKind::Concrete,
            2 => MaterialKind::Wood,
            3 => MaterialKind::Metal,
            4 => MaterialKind::Glass,
            5 => MaterialKind::Stone,
            7 => MaterialKind::Sand,
            _ => MaterialKind::Flesh,
        };
        Self { kind, id, material }
    }
}

pub struct HybridPhysicsWorld {
    pub inner: PhysicsWorld,
}

impl HybridPhysicsWorld {
    pub fn new(fixed_dt: f32) -> Self {
        let mut inner = PhysicsWorld::default();
        inner.gravity = Vector::new(0.0, -18.5, 0.0); // crisp CS-style gravity feel
        inner.integration_parameters.dt = fixed_dt;
        Self { inner }
    }

    pub fn step(&mut self) {
        self.inner.step();
    }

    pub fn add_static_trimesh(&mut self, vertices: Vec<Vec3>, indices: Vec<[u32; 3]>, tag: ColliderTag) -> Option<ColliderHandle> {
        let r_verts: Vec<Vector> = vertices.into_iter().map(to_rapier).collect();
        let col = ColliderBuilder::trimesh(r_verts, indices).ok()?.user_data(tag.pack());
        let rb = RigidBodyBuilder::fixed();
        let (_, ch) = self.inner.insert(rb, col);
        Some(ch)
    }

    /// Inserts a fixed compound collider composed of tight oriented-free axis-aligned cuboids.
    pub fn add_static_compound(&mut self, boxes: &[(Vec3, Vec3)], tag: ColliderTag) -> Option<ColliderHandle> {
        if boxes.is_empty() {
            return None;
        }
        let shapes: Vec<(Pose, SharedShape)> = boxes
            .iter()
            .map(|&(center, half)| {
                (
                    Pose::from_translation(to_rapier(center)),
                    SharedShape::cuboid(half.x.max(0.015), half.y.max(0.015), half.z.max(0.015)),
                )
            })
            .collect();
        let col = ColliderBuilder::compound(shapes).user_data(tag.pack());
        let rb = RigidBodyBuilder::fixed();
        let (_, ch) = self.inner.insert(rb, col);
        Some(ch)
    }

    pub fn add_static_box(&mut self, center: Vec3, half: Vec3, tag: ColliderTag) -> ColliderHandle {
        let rb = RigidBodyBuilder::fixed().translation(to_rapier(center));
        let col = ColliderBuilder::cuboid(half.x, half.y, half.z).user_data(tag.pack());
        let (_rbh, ch) = self.inner.insert(rb, col);
        ch
    }

    pub fn add_dynamic_box(
        &mut self,
        center: Vec3,
        half: Vec3,
        vel: Vec3,
        restitution: f32,
        tag: ColliderTag,
    ) -> (RigidBodyHandle, ColliderHandle) {
        self.add_dynamic_box_oriented(center, half, vel, Vec3::ZERO, Vec3::new(vel.z * 1.3, vel.x * 0.9, vel.y * 1.1), restitution, tag)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_dynamic_box_oriented(
        &mut self,
        center: Vec3,
        half: Vec3,
        vel: Vec3,
        rot_euler: Vec3,
        angvel: Vec3,
        restitution: f32,
        tag: ColliderTag,
    ) -> (RigidBodyHandle, ColliderHandle) {
        let rb = RigidBodyBuilder::dynamic()
            .translation(to_rapier(center))
            .rotation(to_rapier(rot_euler))
            .linvel(to_rapier(vel))
            .angvel(to_rapier(angvel));
        let col = ColliderBuilder::cuboid(half.x, half.y, half.z)
            .restitution(restitution)
            .friction(0.6)
            .user_data(tag.pack());
        self.inner.insert(rb, col)
    }

    pub fn add_dynamic_sphere(
        &mut self,
        center: Vec3,
        radius: f32,
        vel: Vec3,
        restitution: f32,
        tag: ColliderTag,
    ) -> (RigidBodyHandle, ColliderHandle) {
        let rb = RigidBodyBuilder::dynamic()
            .translation(to_rapier(center))
            .linvel(to_rapier(vel));
        let col = ColliderBuilder::ball(radius)
            .restitution(restitution)
            .friction(0.5)
            .user_data(tag.pack());
        self.inner.insert(rb, col)
    }

    pub fn remove_body(&mut self, handle: RigidBodyHandle) {
        self.inner.bodies.remove(
            handle,
            &mut self.inner.islands,
            &mut self.inner.colliders,
            &mut self.inner.impulse_joints,
            &mut self.inner.multibody_joints,
            &mut self.inner.soft_bodies,
            true,
        );
    }

    pub fn remove_collider(&mut self, handle: ColliderHandle) {
        if let Some(col) = self.inner.colliders.get(handle) {
            if let Some(parent) = col.parent() {
                self.remove_body(parent);
                return;
            }
        }
        self.inner.colliders.remove(
            handle,
            &mut self.inner.islands,
            &mut self.inner.bodies,
            &mut self.inner.soft_bodies,
            true,
        );
    }

    pub fn body_transform(&self, handle: RigidBodyHandle) -> Option<(Vec3, Mat4)> {
        let rb = self.inner.bodies.get(handle)?;
        let pos = rb.position();
        let t = Vec3::new(pos.translation.x, pos.translation.y, pos.translation.z);
        let q = Quat::from_xyzw(pos.rotation.x, pos.rotation.y, pos.rotation.z, pos.rotation.w);
        Some((t, Mat4::from_translation(t) * Mat4::from_quat(q)))
    }

    pub fn set_collider_position(&mut self, handle: ColliderHandle, center: Vec3) {
        if let Some(col) = self.inner.colliders.get(handle) {
            if let Some(parent) = col.parent() {
                if let Some(rb) = self.inner.bodies.get_mut(parent) {
                    rb.set_translation(to_rapier(center), true);
                }
            }
        }
    }
}

pub fn to_rapier(v: Vec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

pub fn from_rapier(v: Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
