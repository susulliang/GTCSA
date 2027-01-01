use crate::world::{ColliderKind, ColliderTag, HybridPhysicsWorld, from_rapier, to_rapier};
use glam::{EulerRot, Quat, Vec3};
use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::parry::shape::TypedShape;
use rapier3d::prelude::*;

/// Largest horizontal correction one hull pass may apply to the capsule, in
/// metres. Walking into a car only ever needs a fraction of the capsule radius;
/// the clamp keeps a hull that streams in on top of the player from shoving them
/// across the street in one tick.
pub const HULL_PUSH_MAX_M: f32 = 0.5;

#[derive(Clone, Copy, Debug, Default)]
pub struct CsMovementInput {
    pub wish_dir: Vec3,
    pub jump: bool,
    pub crouch: bool,
    pub walk: bool,
    pub sprint: bool,
}

/// Counter-Strike-inspired kinematic movement controller using Rapier shape sweeps.
pub struct CsPlayerController {
    pub pos: Vec3, // feet position
    pub vel: Vec3,
    pub grounded: bool,
    pub crouch_t: f32, // 0 = standing, 1 = crouched
    pub pre_jump_t: f32,
    pre_jump_timer: f32,
    pub radius: f32,
    pub step_dist_accum: f32,
    /// 1.0 = healthy, lower values model a fractured leg or heavy painkiller
    /// suppression. Applied to every locomotion tier in [`Self::step`].
    pub injury_scale: f32,
    /// `VehicleManager` id of the car the player is sitting in, if any.
    ///
    /// Only this hull is ignored: every other car stays solid for the capsule.
    /// While seated the host parks `pos` inside the cabin, so resolving the
    /// capsule against the occupied chassis would fight that every tick.
    pub occupied_vehicle: Option<u32>,
    /// Visual vertical offset (metres) that smooths out `< 0.40 m` stair
    /// autosteps and step-downs so camera and character glide cleanly up/down
    /// stairs instead of popping per tread.
    pub step_smooth_y: f32,
    kcc: KinematicCharacterController,
}

/// Deterministic movement speed for the requested stance, including the
/// injury multiplier. Kept free of physics state so the rule is unit-testable.
pub fn movement_speed(crouch: bool, walk: bool, sprint: bool, injury_scale: f32) -> f32 {
    let base = if crouch {
        2.0
    } else if walk {
        1.95
    } else if sprint {
        7.6
    } else {
        4.8
    };
    // A broken leg never fully pins the player: sprint collapses first, but a
    // limp still keeps a slow crawl available.
    let scale = injury_scale.clamp(0.35, 1.0);
    (base * scale).max(1.05)
}

impl CsPlayerController {
    pub fn new(spawn_feet: Vec3) -> Self {
        let mut kcc = KinematicCharacterController::default();
        kcc.up = Vector::Y;
        kcc.offset = CharacterLength::Absolute(0.02);
        kcc.slide = true;
        kcc.autostep = Some(CharacterAutostep {
            max_height: CharacterLength::Absolute(0.42),
            min_width: CharacterLength::Absolute(0.18),
            include_dynamic_bodies: false,
        });
        kcc.max_slope_climb_angle = 48.0f32.to_radians();
        kcc.min_slope_slide_angle = 32.0f32.to_radians();
        kcc.snap_to_ground = Some(CharacterLength::Absolute(0.42));

        Self {
            pos: spawn_feet,
            vel: Vec3::ZERO,
            grounded: false,
            crouch_t: 0.0,
            pre_jump_t: 0.0,
            pre_jump_timer: 0.0,
            radius: 0.36,
            step_dist_accum: 0.0,
            injury_scale: 1.0,
            occupied_vehicle: None,
            step_smooth_y: 0.0,
            kcc,
        }
    }

    /// Sets the locomotion multiplier (1.0 healthy, ~0.55 fractured leg,
    /// ~0.8 while painkillers are masking a fracture).
    pub fn set_injury_scale(&mut self, scale: f32) {
        self.injury_scale = scale.clamp(0.35, 1.0);
    }

    pub fn eye_pos(&self) -> Vec3 {
        let eye_h = 1.64 - self.crouch_t * 0.46;
        self.pos + Vec3::Y * (eye_h + self.step_smooth_y)
    }

    /// Visually smoothed feet position for rendering the 3rd-person character
    /// and follow camera without per-tread popping on stairs `< 0.40 m`.
    pub fn visual_feet_pos(&self) -> Vec3 {
        self.pos + Vec3::Y * self.step_smooth_y
    }

    /// Steps CS movement physics and returns `true` if a footstep sound should trigger.
    pub fn step(&mut self, world: &HybridPhysicsWorld, input: CsMovementInput, dt: f32) -> bool {
        let target_crouch = if input.crouch { 1.0 } else { 0.0 };
        self.crouch_t += (target_crouch - self.crouch_t) * (dt * 12.0).min(1.0);

        let max_speed = movement_speed(input.crouch, input.walk, input.sprint, self.injury_scale);

        let wish_dir = Vec3::new(input.wish_dir.x, 0.0, input.wish_dir.z).normalize_or_zero();

        if self.grounded {
            self.apply_friction(dt);
            self.accelerate(wish_dir, max_speed, 10.5, dt);
            if self.pre_jump_timer > 0.0 {
                self.pre_jump_timer = (self.pre_jump_timer - dt).max(0.0);
                let frac = 1.0 - self.pre_jump_timer / 0.095;
                self.pre_jump_t = (frac * std::f32::consts::PI * 0.65).sin().clamp(0.0, 1.0);
                if self.pre_jump_timer <= 0.0 {
                    self.vel.y = 7.4;
                    self.grounded = false;
                    self.pre_jump_t = 0.0;
                }
            } else if input.jump {
                self.pre_jump_timer = 0.095;
                self.pre_jump_t = 0.05;
            } else {
                self.pre_jump_t = 0.0;
            }
        } else {
            self.pre_jump_timer = 0.0;
            self.pre_jump_t = 0.0;
            // CS air strafing: low cap speed (1.1), high accel (14.0)
            self.air_accelerate(wish_dir, 1.15, 14.0, dt);
            self.vel.y -= 18.5 * dt;
        }

        let half_h = 0.56 - self.crouch_t * 0.18;
        let shape = Capsule::new_y(half_h, self.radius);
        let center_y = half_h + self.radius;
        let capsule_height = (half_h + self.radius) * 2.0;
        let shape_pose = Pose::from_translation(to_rapier(self.pos + Vec3::Y * center_y));

        // The occupied chassis is the only car the on-foot capsule ignores.
        let occupied = self.occupied_vehicle;
        let pred = move |_: ColliderHandle, c: &Collider| -> bool {
            let tag = ColliderTag::unpack(c.user_data);
            if tag.kind == ColliderKind::Vehicle && Some(tag.id) == occupied {
                return false;
            }
            tag.kind != ColliderKind::DynamicDebris
                && tag.kind != ColliderKind::BotBody
                && tag.kind != ColliderKind::BotHead
        };
        let filter = QueryFilter::default().predicate(&pred);
        let qp = world.inner.broad_phase.as_query_pipeline(
            world.inner.narrow_phase.query_dispatcher(),
            &world.inner.bodies,
            &world.inner.colliders,
            filter,
        );

        let desired = self.vel * dt;
        let mut hit_floor_or_wall = false;
        let eff = self
            .kcc
            .move_shape(dt, &qp, &shape, &shape_pose, to_rapier(desired), |col| {
                let n = from_rapier(col.hit.normal1);
                if n.y < -0.7 && self.vel.y > 0.0 {
                    self.vel.y = 0.0;
                }
                if n.y.abs() < 0.3 {
                    hit_floor_or_wall = true;
                }
            });

        let was_grounded = self.grounded;
        let actual = from_rapier(eff.translation);
        self.pos += actual;
        self.grounded = eff.grounded;
        // Smooth sudden vertical step-ups / step-downs (< 40 cm) while grounded
        // so climbing or descending stairs glides cleanly instead of popping.
        let stepped_stair =
            was_grounded && self.grounded && actual.y.abs() > 0.012 && actual.y.abs() <= 0.42;
        if stepped_stair {
            self.step_smooth_y = (self.step_smooth_y - actual.y).clamp(-0.42, 0.42);
        }
        // Exponentially relax visual stair offset back to 0 (~14 Hz)
        let decay = (-14.0 * dt.max(0.0)).exp();
        self.step_smooth_y *= decay;
        if self.step_smooth_y.abs() < 1e-4 {
            self.step_smooth_y = 0.0;
        }
        if self.grounded && self.vel.y < 0.0 {
            self.vel.y = 0.0;
        }
        // Do not choke horizontal velocity when an autostep succeeded on a stair riser.
        if hit_floor_or_wall && !stepped_stair && dt > 0.0 {
            let horiz_actual = Vec3::new(actual.x, 0.0, actual.z) / dt;
            self.vel.x = horiz_actual.x;
            self.vel.z = horiz_actual.z;
        }

        // `move_shape` only knows the colliders the last `PhysicsWorld::step`
        // registered in the broad-phase BVH, so a hull that spawned (or was
        // re-posed) since then is invisible to the sweep. Vehicles are the only
        // shapes that appear mid-tick, and there are only a handful of them, so
        // the capsule resolves against their oriented boxes directly. The
        // static city keeps using the swept query above.
        self.resolve_vehicle_hulls(world, capsule_height, occupied);

        // Footstep trigger (silent when walking or crouched)
        if self.grounded && !input.walk && !input.crouch {
            let horiz_speed = Vec3::new(self.vel.x, 0.0, self.vel.z).length();
            if horiz_speed > 2.2 {
                self.step_dist_accum += horiz_speed * dt;
                if self.step_dist_accum >= 2.15 {
                    self.step_dist_accum = 0.0;
                    return true;
                }
            }
        }
        false
    }

    /// Horizontal depenetration against every solid vehicle hull.
    ///
    /// Only the footprint is resolved: the capsule can still land on a roof or
    /// step onto a bonnet through the ordinary swept query. A hull whose world
    /// vertical span does not overlap the capsule (a car under the flyover the
    /// player is walking on) is skipped, so stacked decks never push the player
    /// sideways.
    fn resolve_vehicle_hulls(
        &mut self,
        world: &HybridPhysicsWorld,
        capsule_height: f32,
        occupied: Option<u32>,
    ) {
        for (_, collider) in world.inner.colliders.iter() {
            let tag = ColliderTag::unpack(collider.user_data);
            if tag.kind != ColliderKind::Vehicle || Some(tag.id) == occupied || collider.is_sensor()
            {
                continue;
            }
            let Some(half) = hull_half_extents(collider) else {
                continue;
            };
            // A body that was teleported this tick (hull spawn, proxy follow,
            // police pose sync) only updates its collider's stored world pose on
            // the next step, so derive the pose from the body when there is one.
            let pose = collider_world_pose(world, collider);
            let center = pose.0;
            let rot = pose.1;
            let world_half_y = (rot * Vec3::X).y.abs() * half.x
                + (rot * Vec3::Y).y.abs() * half.y
                + (rot * Vec3::Z).y.abs() * half.z;
            if self.pos.y >= center.y + world_half_y
                || self.pos.y + capsule_height <= center.y - world_half_y
            {
                continue;
            }
            // Yaw-only footprint: the capsule is vertical in world space, so the
            // chassis roll never changes which pavement cell it occupies.
            let yaw = rot.to_euler(EulerRot::YXZ).0;
            let local = Quat::from_rotation_y(-yaw) * (self.pos - center);
            let closest = Vec3::new(
                local.x.clamp(-half.x, half.x),
                0.0,
                local.z.clamp(-half.z, half.z),
            );
            let delta = Vec3::new(local.x - closest.x, 0.0, local.z - closest.z);
            let distance = delta.length();
            let (direction, depth) = if distance > 1e-4 {
                if distance >= self.radius {
                    continue;
                }
                (delta / distance, self.radius - distance)
            } else {
                // Capsule axis inside the footprint: leave by the nearest flank.
                let px = half.x - local.x.abs();
                let pz = half.z - local.z.abs();
                if px <= pz {
                    let sign = if local.x >= 0.0 { 1.0 } else { -1.0 };
                    (Vec3::new(sign, 0.0, 0.0), px + self.radius)
                } else {
                    let sign = if local.z >= 0.0 { 1.0 } else { -1.0 };
                    (Vec3::new(0.0, 0.0, sign), pz + self.radius)
                }
            };
            let depth = depth.min(HULL_PUSH_MAX_M);
            let push = Quat::from_rotation_y(yaw) * (direction * depth);
            self.pos += push;
            let normal = push.normalize_or_zero();
            let inward = self.vel.dot(normal);
            if inward < 0.0 {
                self.vel -= normal * inward;
            }
        }
    }

    fn apply_friction(&mut self, dt: f32) {
        let mut horiz = Vec3::new(self.vel.x, 0.0, self.vel.z);
        let speed = horiz.length();
        if speed < 0.01 {
            self.vel.x = 0.0;
            self.vel.z = 0.0;
            return;
        }
        let stop_speed = 2.6;
        let friction = 5.4;
        let control = speed.max(stop_speed);
        let drop = control * friction * dt;
        let new_speed = (speed - drop).max(0.0);
        horiz *= new_speed / speed;
        self.vel.x = horiz.x;
        self.vel.z = horiz.z;
    }

    fn accelerate(&mut self, wish_dir: Vec3, wish_speed: f32, accel: f32, dt: f32) {
        let current_speed = Vec3::new(self.vel.x, 0.0, self.vel.z).dot(wish_dir);
        let add_speed = wish_speed - current_speed;
        if add_speed <= 0.0 {
            return;
        }
        let accel_speed = (accel * dt * wish_speed).min(add_speed);
        self.vel.x += accel_speed * wish_dir.x;
        self.vel.z += accel_speed * wish_dir.z;
    }

    fn air_accelerate(&mut self, wish_dir: Vec3, wish_speed: f32, accel: f32, dt: f32) {
        let current_speed = Vec3::new(self.vel.x, 0.0, self.vel.z).dot(wish_dir);
        let add_speed = wish_speed - current_speed;
        if add_speed <= 0.0 {
            return;
        }
        let accel_speed = (accel * wish_speed * dt * 6.0).min(add_speed);
        self.vel.x += accel_speed * wish_dir.x;
        self.vel.z += accel_speed * wish_dir.z;
    }
}

/// World pose of a collider, derived from its parent body when it has one.
///
/// `Collider::position` is only refreshed by `PhysicsWorld::step`, so a body
/// that was teleported after the last step would otherwise report its old pose.
fn collider_world_pose(world: &HybridPhysicsWorld, collider: &Collider) -> (Vec3, Quat) {
    let pose = collider
        .parent()
        .and_then(|parent| world.inner.bodies.get(parent))
        .map(|body| match collider.position_wrt_parent() {
            Some(local) => *body.position() * *local,
            None => *body.position(),
        })
        .unwrap_or(*collider.position());
    (
        Vec3::new(pose.translation.x, pose.translation.y, pose.translation.z),
        Quat::from_xyzw(
            pose.rotation.x,
            pose.rotation.y,
            pose.rotation.z,
            pose.rotation.w,
        ),
    )
}

/// Half extents of the authored vehicle collision proxy, if this collider is one.
///
/// Vehicle hulls are cuboids / round cuboids in every shipped GLB, so the
/// capsule pass only needs those two cases; any other shape keeps relying on
/// the swept broad-phase query.
fn hull_half_extents(collider: &Collider) -> Option<Vec3> {
    match collider.shape().as_typed_shape() {
        TypedShape::Cuboid(cuboid) => {
            let h = cuboid.half_extents;
            Some(Vec3::new(h.x, h.y, h.z))
        }
        TypedShape::RoundCuboid(cuboid) => {
            let h = cuboid.inner_shape.half_extents;
            let border = cuboid.border_radius;
            Some(Vec3::new(h.x + border, h.y + border, h.z + border))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{CsPlayerController, HULL_PUSH_MAX_M, movement_speed};
    use crate::world::{ColliderKind, ColliderTag, HybridPhysicsWorld};
    use glam::Vec3;

    const DT: f32 = 1.0 / 128.0;

    fn tag(kind: ColliderKind, id: u32) -> ColliderTag {
        ColliderTag {
            kind,
            id,
            material: engine_core::MaterialKind::Concrete,
        }
    }

    fn flat_world() -> HybridPhysicsWorld {
        let mut world = HybridPhysicsWorld::new(DT);
        world.add_static_box(
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(200.0, 0.5, 200.0),
            tag(ColliderKind::StaticWorld, 0),
        );
        world
    }

    /// Flat street with the ground already registered in the broad-phase BVH,
    /// so only a hull added afterwards is "fresh".
    fn street_world() -> HybridPhysicsWorld {
        let mut world = flat_world();
        world.step();
        world
    }

    /// Parked-car hull: 0.86 × 0.44 × 2.10 m half extents, tyres on `y = 0`.
    fn add_hull(world: &mut HybridPhysicsWorld, center: Vec3, id: u32) -> crate::ColliderHandle {
        world.add_static_box(
            center,
            Vec3::new(0.86, 0.44, 2.10),
            tag(ColliderKind::Vehicle, id),
        )
    }

    fn walk(
        world: &HybridPhysicsWorld,
        from: Vec3,
        wish: Vec3,
        ticks: usize,
    ) -> CsPlayerController {
        let mut controller = CsPlayerController::new(from);
        for _ in 0..ticks {
            controller.step(
                world,
                crate::CsMovementInput {
                    wish_dir: wish,
                    sprint: true,
                    ..Default::default()
                },
                DT,
            );
        }
        controller
    }

    /// The capsule has to stop against a hull that was inserted after the last
    /// `PhysicsWorld::step`, because a car can spawn mid-tick (carjack
    /// promotion, police dispatch, streaming) and the broad-phase BVH only sees
    /// it on the next step.
    #[test]
    fn a_hull_inserted_after_the_last_step_is_solid_immediately() {
        let mut world = street_world();
        add_hull(&mut world, Vec3::new(0.0, 0.44, 0.0), 3);
        // Deliberately no `world.step()`: the BVH has not seen the hull yet.
        let controller = walk(&world, Vec3::new(6.0, 0.0, 0.0), Vec3::NEG_X, 320);
        assert!(
            controller.pos.x >= 0.86 + 0.36 - 0.02,
            "capsule walked into the hull: x = {:.3}",
            controller.pos.x
        );
        assert!(
            controller.pos.x < 2.0,
            "the capsule never reached the hull: x = {:.3}",
            controller.pos.x
        );
    }

    /// A hull the capsule is already standing against must not be re-pushed by
    /// the explicit pass: the end pose is the same with or without a step.
    #[test]
    fn the_hull_pass_matches_the_swept_result_once_the_world_is_stepped() {
        let mut unstepped = street_world();
        add_hull(&mut unstepped, Vec3::new(0.0, 0.44, 0.0), 3);
        let immediate = walk(&unstepped, Vec3::new(6.0, 0.0, 0.0), Vec3::NEG_X, 320);

        let mut stepped = street_world();
        add_hull(&mut stepped, Vec3::new(0.0, 0.44, 0.0), 3);
        stepped.step();
        let swept = walk(&stepped, Vec3::new(6.0, 0.0, 0.0), Vec3::NEG_X, 320);
        assert!(
            (immediate.pos.x - swept.pos.x).abs() < 0.05,
            "timing changed the contact pose: {:.3} vs {:.3}",
            immediate.pos.x,
            swept.pos.x
        );
    }

    /// Seated players ignore their own chassis and nothing else.
    #[test]
    fn only_the_occupied_hull_is_ignored() {
        let mut world = street_world();
        add_hull(&mut world, Vec3::new(0.0, 0.44, 0.0), 3);
        add_hull(&mut world, Vec3::new(0.0, 0.44, 6.0), 4);
        world.step();
        let mut controller = CsPlayerController::new(Vec3::new(0.0, 0.0, 0.0));
        controller.occupied_vehicle = Some(3);
        for _ in 0..96 {
            controller.step(
                &world,
                crate::CsMovementInput {
                    wish_dir: Vec3::Z,
                    ..Default::default()
                },
                DT,
            );
        }
        // Hull 3 was left behind, hull 4 (still solid) stopped the walk.
        assert!(
            controller.pos.z < 6.0 - 2.10 - 0.30,
            "the second car was ignored too: z = {:.3}",
            controller.pos.z
        );
        assert!(
            controller.pos.z > 0.0,
            "the occupied hull blocked the walk out of the cabin: z = {:.3}",
            controller.pos.z
        );
    }

    /// A car parked under a flyover must not push a player walking on the deck
    /// seven metres above it.
    #[test]
    fn a_hull_on_the_deck_below_never_pushes_the_player_above() {
        let mut world = flat_world();
        add_hull(&mut world, Vec3::new(0.0, 0.44, 0.0), 3);
        world.add_static_box(
            Vec3::new(0.0, 7.1, 0.0),
            Vec3::new(40.0, 0.1, 40.0),
            tag(ColliderKind::StaticWorld, 1),
        );
        world.step();
        // Walk across the deck, straight over the car below.
        let controller = walk(&world, Vec3::new(-8.0, 7.2, 0.0), Vec3::X, 320);
        assert!(
            controller.pos.y > 6.9,
            "the lower hull dragged the player off the deck: y = {:.3}",
            controller.pos.y
        );
        assert!(
            controller.pos.x > 8.0,
            "the lower hull stopped the deck walk: x = {:.3}",
            controller.pos.x
        );
    }

    /// A car that drives into a standing player shoves them out instead of
    /// passing through them.
    #[test]
    fn a_moving_hull_pushes_a_standing_player_out() {
        let mut world = street_world();
        let collider = add_hull(&mut world, Vec3::new(-3.0, 0.44, 0.0), 3);
        world.step();
        let body = world
            .inner
            .colliders
            .get(collider)
            .and_then(|collider| collider.parent())
            .expect("static hull has a body");
        let mut controller = CsPlayerController::new(Vec3::new(0.0, 0.0, 0.0));
        let idle = crate::CsMovementInput::default();
        controller.step(&world, idle, DT);
        assert!(
            controller.pos.x.abs() < 0.1,
            "the capsule moved before the hull did: x = {:.3}",
            controller.pos.x
        );
        // The hull drives 3 m into the standing player between two ticks.
        world.reset_body_pose(body, Vec3::new(0.0, 0.44, 0.0), glam::Quat::IDENTITY);
        for _ in 0..8 {
            controller.step(&world, idle, DT);
        }
        assert!(
            controller.pos.x.abs() >= 0.86 + 0.36 - 0.02,
            "the hull stayed intangible: x = {:.3}",
            controller.pos.x
        );
    }

    #[test]
    fn injury_scales_every_movement_tier() {
        assert_eq!(movement_speed(false, false, false, 1.0), 4.8);
        assert!((movement_speed(false, false, false, 0.55) - 2.64).abs() < 1e-4);
        assert!(movement_speed(false, false, true, 0.55) < movement_speed(false, false, true, 1.0));
        assert!(
            movement_speed(true, false, false, 1.0) < movement_speed(false, true, false, 1.0) + 0.1
        );
    }

    #[test]
    fn injury_is_clamped_to_a_playable_limp() {
        assert!((movement_speed(false, false, true, 0.0) - (7.6 * 0.35)).abs() < 1e-4);
        assert!(movement_speed(true, false, false, 0.0) >= 1.05);
        assert!((movement_speed(false, false, false, 9.0) - 4.8).abs() < 1e-4);
    }

    #[test]
    fn the_hull_push_stays_bounded() {
        assert!(
            HULL_PUSH_MAX_M > 0.36,
            "a walking tick needs the full radius"
        );
        assert!(
            HULL_PUSH_MAX_M < 1.0,
            "a hull may never teleport the player"
        );
    }
}
