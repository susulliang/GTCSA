//! GTA-style chase camera for a driven vehicle (Workstream E, step E2).
//!
//! The camera orbits the vehicle at a length-scaled distance, lazily realigns
//! behind the velocity vector after 1.1 s without mouse input, widens the FOV with
//! speed, and pulls in when a building sits between the camera and the car. The
//! [raycast](engine_physics::cast_ray_world) uses world geometry only, so vehicles,
//! debris and bots never make the camera snap around.

use engine_physics::{ColliderKind, HybridPhysicsWorld, cast_ray_world};
use glam::Vec3;

/// Seconds without mouse input before the camera drifts back behind the car.
pub const CHASE_CAMERA_RETURN_SECS: f32 = 1.1;
/// Lowest speed (m/s) at which the camera aligns to the velocity vector.
pub const CHASE_CAMERA_ALIGN_SPEED: f32 = 2.0;
/// Closest the occlusion probe may pull the camera.
pub const CHASE_CAMERA_MIN_DISTANCE: f32 = 2.4;
/// Widest FOV at top speed, blended from the gameplay camera's 74°.
pub const CHASE_CAMERA_MAX_FOV: f32 = 86.0;

/// One frame of look input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChaseCameraInput {
    /// Horizontal mouse delta in radians (already scaled by the host).
    pub mouse_dx: f32,
    /// Vertical mouse delta in radians.
    pub mouse_dy: f32,
    pub dt: f32,
}

/// Resolved camera pose handed to the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChaseCameraShot {
    pub position: Vec3,
    pub target: Vec3,
    pub fov_deg: f32,
    pub shake: f32,
}

/// Spring-damped orbit camera used while driving.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChaseCamera {
    /// Orbit yaw around the vehicle (equals the vehicle yaw when behind).
    pub yaw: f32,
    /// Orbit pitch (positive looks down from above).
    pub pitch: f32,
    /// Current distance from the target, after occlusion.
    pub distance: f32,
    /// Seconds since the last mouse look.
    pub free_look_secs: f32,
    pub position: Vec3,
    pub target: Vec3,
    /// Damage / explosion camera shake amount (decays).
    pub shake: f32,
    /// Actor id of the hull being driven. Only that vehicle is pierced by the
    /// occlusion probe; every other vehicle is a solid occluder so the boom
    /// never parks inside a parked car.
    pub pierce_vehicle: Option<u32>,
    fov_deg: f32,
    time: f32,
    initialized: bool,
}

impl ChaseCamera {
    pub fn new(vehicle_pos: Vec3, vehicle_yaw: f32) -> Self {
        Self {
            yaw: vehicle_yaw,
            pitch: 0.20,
            distance: 6.2,
            free_look_secs: 0.0,
            position: vehicle_pos,
            target: vehicle_pos,
            shake: 0.0,
            pierce_vehicle: None,
            fov_deg: 74.0,
            time: 0.0,
            initialized: false,
        }
    }

    fn base_distance(vehicle_len: f32) -> f32 {
        (5.4 + vehicle_len * 0.30).clamp(5.4, 7.2)
    }

    fn base_height(vehicle_len: f32) -> f32 {
        (1.9 + vehicle_len * 0.10).clamp(1.9, 2.6)
    }

    /// Adds camera shake (0..1); explosions use ~0.8, dents ~0.2.
    pub fn add_shake(&mut self, amount: f32) {
        self.shake = (self.shake + amount.max(0.0)).min(1.2);
    }

    /// Force the next frame to snap instead of springing (vehicle teleport).
    pub fn snap(&mut self) {
        self.initialized = false;
    }

    /// Advances the camera. `vehicle_yaw` is the chassis heading; `vehicle_vel`
    /// is its world velocity; `vehicle_len` is the authored length in metres.
    pub fn update(
        &mut self,
        world: &HybridPhysicsWorld,
        vehicle_pos: Vec3,
        vehicle_vel: Vec3,
        vehicle_yaw: f32,
        vehicle_len: f32,
        base_fov: f32,
        max_speed_mps: f32,
        input: ChaseCameraInput,
    ) -> ChaseCameraShot {
        let dt = input.dt.clamp(0.0, 0.1);
        self.time += dt;

        let looking = input.mouse_dx.abs() + input.mouse_dy.abs() > 1e-5;
        if looking {
            self.yaw -= input.mouse_dx;
            self.pitch = (self.pitch + input.mouse_dy).clamp(-0.35, 0.95);
            self.free_look_secs = CHASE_CAMERA_RETURN_SECS;
        } else {
            self.free_look_secs = (self.free_look_secs - dt).max(0.0);
        }

        // After the free-look window, lazily align to the motion direction (or
        // to the chassis heading when the car is nearly stopped).
        if self.free_look_secs <= 0.0 {
            let speed = vehicle_vel.length();
            let target_yaw = if speed > CHASE_CAMERA_ALIGN_SPEED {
                (-vehicle_vel.x).atan2(-vehicle_vel.z)
            } else {
                vehicle_yaw
            };
            self.yaw = lerp_angle(self.yaw, target_yaw, (dt * 2.4).min(1.0));
            self.pitch += (0.20 - self.pitch) * (dt * 1.8).min(1.0);
        }

        let target = vehicle_pos + Vec3::Y * Self::base_height(vehicle_len);
        let base_distance = Self::base_distance(vehicle_len);
        let cos_pitch = self.pitch.cos();
        let dir = Vec3::new(
            self.yaw.sin() * cos_pitch,
            self.pitch.sin(),
            self.yaw.cos() * cos_pitch,
        )
        .normalize_or_zero();

        // Occlusion: shorten the boom until the wall is behind the near plane.
        // The driven hull is pierced (the probe starts above its roof, so it
        // only matters when the boom dips), every other vehicle counts as an
        // occluder: the boom must not park inside a parked car.
        let mut distance = base_distance;
        let mut probe = target;
        let mut travelled = 0.0f32;
        let mut remaining = base_distance + 0.2;
        for _ in 0..3 {
            let Some(hit) = cast_ray_world(world, probe, dir, remaining) else {
                break;
            };
            let pierce =
                hit.tag.kind == ColliderKind::Vehicle && self.pierce_vehicle == Some(hit.tag.id);
            if !pierce {
                distance = (travelled + hit.distance - 0.42)
                    .clamp(CHASE_CAMERA_MIN_DISTANCE, base_distance);
                break;
            }
            let step = hit.distance + 0.05;
            if step >= remaining {
                break;
            }
            probe += dir * step;
            travelled += step;
            remaining -= step;
        }
        self.distance += (distance - self.distance) * (dt * 14.0).min(1.0);

        let mut desired = target + dir * self.distance;
        if desired.y < 0.45 {
            desired.y = 0.45;
        }

        if !self.initialized || dt <= 0.0 {
            self.position = desired;
            self.target = target;
            self.initialized = true;
        } else {
            let blend = 1.0 - (-dt * 9.0).exp();
            self.position += (desired - self.position) * blend;
            self.target += (target - self.target) * blend.min(1.0);
        }

        let speed_ratio = (vehicle_vel.length() / max_speed_mps.max(1.0)).clamp(0.0, 1.0);
        let wanted_fov =
            base_fov + speed_ratio.powf(1.4) * (CHASE_CAMERA_MAX_FOV - base_fov).max(0.0);
        self.fov_deg += (wanted_fov - self.fov_deg) * (dt * 4.0).min(1.0);

        self.shake *= (-dt * 6.0).exp();
        let shake_offset = if self.shake > 1e-3 {
            Vec3::new(
                (self.time * 37.0).sin(),
                (self.time * 53.0 + 1.3).sin() * 0.6,
                (self.time * 41.0 + 2.1).sin(),
            ) * self.shake
                * 0.16
        } else {
            Vec3::ZERO
        };

        ChaseCameraShot {
            position: self.position + shake_offset,
            target: self.target,
            fov_deg: self.fov_deg.clamp(65.0, 92.0),
            shake: self.shake,
        }
    }
}

/// Shortest-path angle interpolation in radians.
fn lerp_angle(from: f32, to: f32, t: f32) -> f32 {
    let mut delta = (to - from) % std::f32::consts::TAU;
    if delta > std::f32::consts::PI {
        delta -= std::f32::consts::TAU;
    } else if delta < -std::f32::consts::PI {
        delta += std::f32::consts::TAU;
    }
    from + delta * t.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_physics::{ColliderKind, ColliderTag};

    fn flat_world() -> HybridPhysicsWorld {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        world.add_static_box(
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(300.0, 0.5, 300.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: engine_core::MaterialKind::Concrete,
            },
        );
        world
    }

    fn frame(
        camera: &mut ChaseCamera,
        world: &HybridPhysicsWorld,
        vel: Vec3,
        mouse_dx: f32,
    ) -> ChaseCameraShot {
        camera.update(
            world,
            Vec3::ZERO,
            vel,
            0.0,
            4.6,
            74.0,
            30.0,
            ChaseCameraInput {
                mouse_dx,
                mouse_dy: 0.0,
                dt: 1.0 / 60.0,
            },
        )
    }

    #[test]
    fn chase_camera_sits_behind_and_above_the_vehicle() {
        let world = flat_world();
        let mut camera = ChaseCamera::new(Vec3::ZERO, 0.0);
        let mut shot = frame(&mut camera, &world, Vec3::ZERO, 0.0);
        for _ in 0..30 {
            shot = frame(&mut camera, &world, Vec3::ZERO, 0.0);
        }
        assert!(
            shot.position.z > 4.0,
            "camera not behind: {:?}",
            shot.position
        );
        assert!(shot.position.y > 1.5, "camera too low: {:?}", shot.position);
        assert!(shot.fov_deg >= 73.0 && shot.fov_deg <= 80.0);
    }

    #[test]
    fn occlusion_pulls_the_camera_in_front_of_a_wall() {
        let mut world = flat_world();
        world.add_static_box(
            Vec3::new(0.0, 2.0, 4.2),
            Vec3::new(4.0, 2.5, 0.3),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 2,
                material: engine_core::MaterialKind::Concrete,
            },
        );
        world.step();
        let mut camera = ChaseCamera::new(Vec3::ZERO, 0.0);
        let mut shot = frame(&mut camera, &world, Vec3::ZERO, 0.0);
        for _ in 0..40 {
            shot = frame(&mut camera, &world, Vec3::ZERO, 0.0);
        }
        assert!(
            camera.distance < 4.0,
            "occlusion did not shorten the boom: {}",
            camera.distance
        );
        assert!(
            shot.position.z < 4.0,
            "camera clipped through the wall: {:?}",
            shot.position
        );
    }

    #[test]
    fn fov_widens_with_speed() {
        let world = flat_world();
        let mut slow = ChaseCamera::new(Vec3::ZERO, 0.0);
        let mut fast = ChaseCamera::new(Vec3::ZERO, 0.0);
        let mut slow_shot = frame(&mut slow, &world, Vec3::new(0.0, 0.0, -3.0), 0.0);
        let mut fast_shot = frame(&mut fast, &world, Vec3::new(0.0, 0.0, -30.0), 0.0);
        for _ in 0..120 {
            slow_shot = frame(&mut slow, &world, Vec3::new(0.0, 0.0, -3.0), 0.0);
            fast_shot = frame(&mut fast, &world, Vec3::new(0.0, 0.0, -30.0), 0.0);
        }
        let slow_fov = slow_shot.fov_deg;
        let fast_fov = fast_shot.fov_deg;
        assert!(
            fast_shot.position.z > 4.0,
            "moving chase camera should trail behind -Z velocity: {:?}",
            fast_shot.position
        );
        assert!(fast_fov > slow_fov + 4.0, "slow {slow_fov} fast {fast_fov}");
        assert!(fast_fov <= CHASE_CAMERA_MAX_FOV + 0.1);
    }

    #[test]
    fn free_look_returns_behind_after_the_delay() {
        let world = flat_world();
        let mut camera = ChaseCamera::new(Vec3::ZERO, 0.0);
        for _ in 0..10 {
            frame(&mut camera, &world, Vec3::ZERO, 0.0);
        }
        frame(&mut camera, &world, Vec3::ZERO, 0.9);
        assert!(
            camera.yaw.abs() > 0.5,
            "mouse did not orbit: {}",
            camera.yaw
        );
        assert!(camera.free_look_secs > CHASE_CAMERA_RETURN_SECS - 0.02);
        for _ in 0..150 {
            frame(&mut camera, &world, Vec3::ZERO, 0.0);
        }
        assert!(
            camera.yaw.abs() < 0.1,
            "camera did not realign behind: {}",
            camera.yaw
        );
    }

    #[test]
    fn shake_decays_to_zero() {
        let world = flat_world();
        let mut camera = ChaseCamera::new(Vec3::ZERO, 0.0);
        camera.add_shake(1.0);
        let first = frame(&mut camera, &world, Vec3::ZERO, 0.0);
        assert!(first.shake > 0.5);
        let mut shot = first;
        for _ in 0..180 {
            shot = frame(&mut camera, &world, Vec3::ZERO, 0.0);
        }
        assert!(shot.shake < 0.01, "shake stuck at {}", shot.shake);
    }
}
