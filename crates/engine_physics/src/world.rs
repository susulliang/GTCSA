use engine_core::MaterialKind;
use glam::{Mat4, Quat, Vec3};
use rapier3d::prelude::*;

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
    Vehicle = 10,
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
            10 => ColliderKind::Vehicle,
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
            8 => MaterialKind::LedScreen,
            _ => MaterialKind::Flesh,
        };
        Self { kind, id, material }
    }
}

/// Position, orientation and velocity of a rigid body in one fixed tick.
/// Vehicles read this once per step and derive forward/up/right from `rot`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyKinematics {
    pub pos: Vec3,
    pub rot: Quat,
    pub linvel: Vec3,
    pub angvel: Vec3,
}

impl BodyKinematics {
    /// Chassis forward. The vehicle blueprint authors the nose at `-Z`, so this
    /// is `rot * -Z`; callers that work in engine space rotate their mounts
    /// accordingly.
    pub fn forward(&self) -> Vec3 {
        self.rot * Vec3::NEG_Z
    }

    pub fn up(&self) -> Vec3 {
        self.rot * Vec3::Y
    }

    pub fn right(&self) -> Vec3 {
        self.rot * Vec3::X
    }

    /// Velocity of the point at `world_point` attached to the body: v + w x r.
    pub fn point_velocity(&self, world_point: Vec3) -> Vec3 {
        self.linvel + self.angvel.cross(world_point - self.pos)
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

    pub fn add_static_trimesh(
        &mut self,
        vertices: Vec<Vec3>,
        indices: Vec<[u32; 3]>,
        tag: ColliderTag,
    ) -> Option<ColliderHandle> {
        let r_verts: Vec<Vector> = vertices.into_iter().map(to_rapier).collect();
        let col = ColliderBuilder::trimesh(r_verts, indices)
            .ok()?
            .user_data(tag.pack());
        let rb = RigidBodyBuilder::fixed();
        let (_, ch) = self.inner.insert(rb, col);
        Some(ch)
    }

    /// Inserts a fixed compound collider composed of tight oriented-free axis-aligned cuboids.
    pub fn add_static_compound(
        &mut self,
        boxes: &[(Vec3, Vec3)],
        tag: ColliderTag,
    ) -> Option<ColliderHandle> {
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

    /// Static box turned about +Y by `yaw` radians (v0.2.9 city wall).
    ///
    /// The generated city walls are long chords at arbitrary bearings; an
    /// axis-aligned box would either cut the street behind a diagonal wall or
    /// leave a gap in front of it.
    pub fn add_static_box_oriented(
        &mut self,
        center: Vec3,
        half: Vec3,
        yaw: f32,
        tag: ColliderTag,
    ) -> ColliderHandle {
        let rb = RigidBodyBuilder::fixed()
            .translation(to_rapier(center))
            .rotation(to_rapier(Vec3::new(0.0, yaw, 0.0)));
        let col = ColliderBuilder::cuboid(half.x, half.y, half.z).user_data(tag.pack());
        let (_rbh, ch) = self.inner.insert(rb, col);
        ch
    }

    /// Static box at its own bearing *and* grade (v0.4.1 vertical stream).
    ///
    /// `pitch` is measured about the box's own `+X` after the yaw and is
    /// positive when the box's local `+Z` end lifts: a ramp deck therefore
    /// carries its grade in one collider instead of a staircase of boxes that
    /// a vehicle would rattle across.
    pub fn add_static_box_tilted(
        &mut self,
        center: Vec3,
        half: Vec3,
        yaw: f32,
        pitch: f32,
        tag: ColliderTag,
    ) -> ColliderHandle {
        let rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch);
        let (axis, angle) = rotation.to_axis_angle();
        let rb = RigidBodyBuilder::fixed()
            .translation(to_rapier(center))
            .rotation(to_rapier(axis * angle));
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
        self.add_dynamic_box_oriented(
            center,
            half,
            vel,
            Vec3::ZERO,
            Vec3::new(vel.z * 1.3, vel.x * 0.9, vel.y * 1.1),
            restitution,
            tag,
        )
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

    /// Spawns a drivable vehicle chassis: a dynamic body whose rounded-box
    /// collider is raised by `clearance` so the hull never snags on road seams,
    /// with the centre of mass lowered below the hull centre for stable cornering.
    ///
    /// `half` is the authored collision proxy half size; the returned body's
    /// origin is the proxy centre, which is also the origin the vehicle model
    /// (nose `-Z`, tyres on `y = 0`) is drawn around.
    #[allow(clippy::too_many_arguments)]
    pub fn add_vehicle_body(
        &mut self,
        center: Vec3,
        half: Vec3,
        mass: f32,
        clearance: f32,
        tag: ColliderTag,
    ) -> (RigidBodyHandle, ColliderHandle) {
        let half = Vec3::new(half.x.max(0.2), half.y.max(0.2), half.z.max(0.2));
        let clearance = clearance.clamp(0.04, half.y * 1.2);
        let collider_half_y = (half.y - clearance).max(0.15);
        let collider_center_y = -half.y + clearance + collider_half_y;
        let mass = mass.max(1.0);
        // Rotational inertia of the usable hull box about the lowered centre of
        // mass. Kept analytic so two runs with the same spawn are identical.
        let inertia = Vec3::new(
            mass / 12.0 * ((2.0 * collider_half_y).powi(2) + (2.0 * half.z).powi(2)),
            mass / 12.0 * ((2.0 * half.x).powi(2) + (2.0 * half.z).powi(2)),
            mass / 12.0 * ((2.0 * half.x).powi(2) + (2.0 * collider_half_y).powi(2)),
        );
        let com_y = -half.y * 0.45;
        // Explicit mass properties on the collider, with the centre of mass
        // shifted down relative to the hull centre. The collider's own frame is
        // offset by `collider_center_y`, so the COM is stored relative to it.
        let props = MassProperties::new(
            Vector::new(0.0, com_y - collider_center_y, 0.0),
            mass,
            Vector::new(inertia.x, inertia.y, inertia.z),
        );
        let rb = RigidBodyBuilder::dynamic()
            .translation(to_rapier(center))
            .linear_damping(0.06)
            .angular_damping(0.85)
            .can_sleep(false)
            .ccd_enabled(true);
        let border = 0.06f32.min(collider_half_y * 0.4);
        let col = ColliderBuilder::round_cuboid(
            half.x - border,
            collider_half_y - border,
            half.z - border,
            border,
        )
        .translation(Vector::new(0.0, collider_center_y, 0.0))
        .mass_properties(props)
        .friction(0.65)
        .restitution(0.02)
        .user_data(tag.pack());
        self.inner.insert(rb, col)
    }

    /// Pose, orientation and velocity of one body, or `None` if it was removed.
    pub fn body_kinematics(&self, handle: RigidBodyHandle) -> Option<BodyKinematics> {
        let rb = self.inner.bodies.get(handle)?;
        let pos = rb.position();
        Some(BodyKinematics {
            pos: Vec3::new(pos.translation.x, pos.translation.y, pos.translation.z),
            rot: Quat::from_xyzw(
                pos.rotation.x,
                pos.rotation.y,
                pos.rotation.z,
                pos.rotation.w,
            ),
            linvel: from_rapier(rb.linvel()),
            angvel: from_rapier(rb.angvel()),
        })
    }

    /// Applies a force and torque for one fixed tick as an equivalent impulse,
    /// so the values do not leak into the next step. `dt` must be the same fixed
    /// step the world is stepped with (128 Hz).
    pub fn apply_body_force_and_torque(
        &mut self,
        handle: RigidBodyHandle,
        force: Vec3,
        torque: Vec3,
        dt: f32,
    ) {
        if dt <= 0.0 || !force.is_finite() || !torque.is_finite() {
            return;
        }
        let Some(rb) = self.inner.bodies.get_mut(handle) else {
            return;
        };
        rb.apply_impulse(to_rapier(force * dt), true);
        rb.apply_torque_impulse(to_rapier(torque * dt), true);
    }

    /// Applies an instantaneous impulse at the centre of mass (prop smashes,
    /// explosion knock-back, handbrake-style assists).
    pub fn apply_body_impulse(&mut self, handle: RigidBodyHandle, impulse: Vec3) {
        if !impulse.is_finite() {
            return;
        }
        if let Some(rb) = self.inner.bodies.get_mut(handle) {
            rb.apply_impulse(to_rapier(impulse), true);
        }
    }

    /// Sets both velocities without moving the body (used by tests, ramps and
    /// the host when a vehicle leaves a trailer).
    pub fn set_body_velocities(&mut self, handle: RigidBodyHandle, linvel: Vec3, angvel: Vec3) {
        let Some(rb) = self.inner.bodies.get_mut(handle) else {
            return;
        };
        rb.set_linvel(to_rapier(linvel), true);
        rb.set_angvel(to_rapier(angvel), true);
    }

    /// Teleports a body and clears its velocities (vehicle recovery after a
    /// rollover or a spawn reset).
    pub fn reset_body_pose(&mut self, handle: RigidBodyHandle, pos: Vec3, rot: Quat) {
        let Some(rb) = self.inner.bodies.get_mut(handle) else {
            return;
        };
        rb.set_translation(to_rapier(pos), true);
        rb.set_rotation(to_rapier_quat(rot), true);
        rb.set_linvel(Vector::ZERO, true);
        rb.set_angvel(Vector::ZERO, true);
    }

    /// True when a sphere of `radius` at `center` touches no collider. Used for
    /// safe vehicle exit spots and door clearance.
    pub fn is_position_clear(&self, center: Vec3, radius: f32) -> bool {
        let ball = Ball::new(radius.max(0.01));
        let pose = Pose::from_translation(to_rapier(center));
        let qp = self.inner.broad_phase.as_query_pipeline(
            self.inner.narrow_phase.query_dispatcher(),
            &self.inner.bodies,
            &self.inner.colliders,
            QueryFilter::default(),
        );
        qp.cast_shape(
            &pose,
            Vector::new(0.0, -0.01, 0.0),
            &ball,
            rapier3d::parry::query::ShapeCastOptions::with_max_time_of_impact(0.01),
        )
        .is_none()
    }

    pub fn body_transform(&self, handle: RigidBodyHandle) -> Option<(Vec3, Mat4)> {
        let rb = self.inner.bodies.get(handle)?;
        let pos = rb.position();
        let t = Vec3::new(pos.translation.x, pos.translation.y, pos.translation.z);
        let q = Quat::from_xyzw(
            pos.rotation.x,
            pos.rotation.y,
            pos.rotation.z,
            pos.rotation.w,
        );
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

pub fn to_rapier_quat(q: Quat) -> Rotation {
    Rotation::from_xyzw(q.x, q.y, q.z, q.w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::MaterialKind;

    fn tag(kind: ColliderKind, id: u32) -> ColliderTag {
        ColliderTag {
            kind,
            id,
            material: MaterialKind::Concrete,
        }
    }

    fn flat_world() -> HybridPhysicsWorld {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        world.add_static_box(
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(200.0, 0.5, 200.0),
            tag(ColliderKind::StaticWorld, 0),
        );
        world.step();
        world
    }

    #[test]
    fn vehicle_body_reports_authored_mass_and_a_lowered_com() {
        let mut world = flat_world();
        let half = Vec3::new(0.9, 0.9, 2.2);
        let (body, _collider) = world.add_vehicle_body(
            Vec3::new(0.0, half.y, 0.0),
            half,
            1_500.0,
            0.32,
            tag(ColliderKind::Vehicle, 7),
        );
        let rb = world.inner.bodies.get(body).expect("vehicle body");
        assert!((rb.mass() - 1_500.0).abs() < 15.0, "mass {}", rb.mass());
        // Standard box density would put the COM at 0; the vehicle body drops it.
        assert!(
            rb.local_center_of_mass().y < -0.2,
            "COM y {}",
            rb.local_center_of_mass().y
        );
    }

    #[test]
    fn force_and_torque_are_applied_for_exactly_one_tick() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let (body, _) = world.add_vehicle_body(
            Vec3::new(0.0, 10.0, 0.0),
            Vec3::new(0.9, 0.9, 2.2),
            1_500.0,
            0.32,
            tag(ColliderKind::Vehicle, 1),
        );
        let dt = 1.0 / 128.0;
        world.apply_body_force_and_torque(
            body,
            Vec3::new(0.0, 60_000.0, 0.0),
            Vec3::new(0.0, 1_200.0, 0.0),
            dt,
        );
        world.step();
        let kin = world.body_kinematics(body).expect("kinematics");
        assert!(kin.linvel.y > 0.05, "linvel {:?}", kin.linvel);
        assert!(kin.angvel.y.abs() > 0.001, "angvel {:?}", kin.angvel);
        let upward_speed = kin.linvel.y;
        world.step();
        let kin = world.body_kinematics(body).expect("kinematics");
        // No force queued for the second tick: gravity alone decelerates.
        assert!(
            kin.linvel.y < upward_speed,
            "force leaked into the next tick: {} -> {}",
            upward_speed,
            kin.linvel.y
        );
    }

    #[test]
    fn wheel_ray_can_ignore_the_vehicle_hull() {
        let mut world = flat_world();
        let half = Vec3::new(0.9, 0.9, 2.2);
        let (body, _) = world.add_vehicle_body(
            Vec3::new(0.0, half.y, 0.0),
            half,
            1_500.0,
            0.32,
            tag(ColliderKind::Vehicle, 3),
        );
        world.step();
        let hub = Vec3::new(0.0, 0.5, -1.4);
        let ignored = crate::cast_vehicle_wheel_ray(&world, hub, -Vec3::Y, 2.0, body)
            .expect("ground under the wheel");
        assert!(
            (ignored.distance - 0.5).abs() < 0.02,
            "wheel ray hit at {} m, expected ground at 0.5",
            ignored.distance
        );
        assert_eq!(ignored.tag.kind, ColliderKind::StaticWorld);
        // Without the filter the hull (bottom at 0.32) shadows the ground.
        let blocked = crate::cast_ray(&world, hub, -Vec3::Y, 2.0, false).expect("hull hit");
        assert!(
            blocked.distance < 0.35,
            "hull should be hit at 0.18 m, got {}",
            blocked.distance
        );
    }

    #[test]
    fn reset_body_pose_clears_velocities_and_round_trips_the_heading() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let (body, _) = world.add_vehicle_body(
            Vec3::new(0.0, 5.0, 0.0),
            Vec3::new(0.9, 0.9, 2.2),
            1_500.0,
            0.32,
            tag(ColliderKind::Vehicle, 2),
        );
        let yaw = 0.7;
        world.reset_body_pose(body, Vec3::new(3.0, 1.0, -4.0), Quat::from_rotation_y(yaw));
        let kin = world.body_kinematics(body).expect("kinematics");
        assert!((kin.pos - Vec3::new(3.0, 1.0, -4.0)).length() < 1e-4);
        assert!(kin.linvel.length() < 1e-5 && kin.angvel.length() < 1e-5);
        let expected = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
        assert!((kin.forward() - expected).length() < 1e-4);
        assert!((kin.up() - Vec3::Y).length() < 1e-4);
    }

    #[test]
    fn position_clearance_detects_static_walls() {
        let mut world = flat_world();
        assert!(world.is_position_clear(Vec3::new(0.0, 1.0, 0.0), 0.4));
        world.add_static_box(
            Vec3::new(3.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0),
            tag(ColliderKind::StaticWorld, 1),
        );
        world.step();
        assert!(!world.is_position_clear(Vec3::new(3.0, 1.0, 0.0), 0.4));
        assert!(world.is_position_clear(Vec3::new(0.0, 1.0, 0.0), 0.4));
    }
}
