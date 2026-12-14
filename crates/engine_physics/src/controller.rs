use crate::world::{ColliderKind, ColliderTag, HybridPhysicsWorld, from_rapier, to_rapier};
use glam::Vec3;
use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::prelude::*;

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
            max_height: CharacterLength::Absolute(0.45),
            min_width: CharacterLength::Absolute(0.25),
            include_dynamic_bodies: false,
        });
        kcc.max_slope_climb_angle = 46.0f32.to_radians();
        kcc.min_slope_slide_angle = 30.0f32.to_radians();
        kcc.snap_to_ground = Some(CharacterLength::Absolute(0.25));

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
        self.pos + Vec3::Y * eye_h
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
        let shape_pose = Pose::from_translation(to_rapier(self.pos + Vec3::Y * center_y));

        let pred = |_: ColliderHandle, c: &Collider| -> bool {
            let tag = ColliderTag::unpack(c.user_data);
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

        let actual = from_rapier(eff.translation);
        self.pos += actual;
        self.grounded = eff.grounded;
        if self.grounded && self.vel.y < 0.0 {
            self.vel.y = 0.0;
        }
        if hit_floor_or_wall && dt > 0.0 {
            let horiz_actual = Vec3::new(actual.x, 0.0, actual.z) / dt;
            self.vel.x = horiz_actual.x;
            self.vel.z = horiz_actual.z;
        }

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

#[cfg(test)]
mod tests {
    use super::movement_speed;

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
}
