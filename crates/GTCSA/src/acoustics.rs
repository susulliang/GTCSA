//! Map-specific acoustic zone classification and wall occlusion for the v0.2.1
//! audio model. `map_hk_cyberpunk.rs` is owned by the level designer, so the
//! zone volumes live here and are matched against the published layout.
#![allow(dead_code)]

use engine_audio::AcousticZone;
use engine_physics::{HybridPhysicsWorld, cast_ray};
use glam::Vec3;

/// Classifies a listener position into one of the five authored HK volumes.
/// Priority runs from the most enclosed space to the open boulevard.
pub fn classify(pos: Vec3, indoor_factor: f32) -> AcousticZone {
    let x = pos.x.abs();
    let z = pos.z;

    // MTR underpass around the CT spawn at z = -42.
    if z < -32.5 && x < 9.5 {
        return AcousticZone::MtrTunnel;
    }
    // Enclosed stair/elevator cores flanking the underpass mouth.
    if z >= -32.5 && z < -22.0 && x > 8.5 {
        return AcousticZone::ConcreteStairwell;
    }
    // Glass arcades between the boulevard and the side streets.
    if (8.5..18.5).contains(&x) && (-24.0..24.0).contains(&z) {
        return AcousticZone::GlassAtrium;
    }
    // West neon alley / east market canyons.
    if x > 20.0 {
        return AcousticZone::NarrowAlley;
    }
    if indoor_factor > 0.5 {
        return AcousticZone::GlassAtrium;
    }
    AcousticZone::OpenStreet
}

/// 0 = clear line of sight, 1 = fully blocked. Used for the low-pass/volume
/// occlusion path in `AudioSystem::play_3d_occluded`.
pub fn source_occlusion(physics: &HybridPhysicsWorld, listener: Vec3, source: Vec3) -> f32 {
    let delta = source - listener;
    let dist = delta.length();
    if dist < 0.6 {
        return 0.0;
    }
    if cast_ray(physics, listener, delta / dist, dist - 0.4, true).is_some() {
        0.75
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underpass_and_stairwell_are_identified() {
        assert_eq!(
            classify(Vec3::new(0.0, 0.2, -40.0), 0.0),
            AcousticZone::MtrTunnel
        );
        assert_eq!(
            classify(Vec3::new(12.0, 0.2, -28.0), 0.0),
            AcousticZone::ConcreteStairwell
        );
    }

    #[test]
    fn alleys_arcades_and_street_are_distinct() {
        assert_eq!(
            classify(Vec3::new(-27.0, 0.2, 6.0), 0.0),
            AcousticZone::NarrowAlley
        );
        assert_eq!(
            classify(Vec3::new(28.0, 0.2, 8.0), 0.0),
            AcousticZone::NarrowAlley
        );
        assert_eq!(
            classify(Vec3::new(12.0, 0.2, 6.0), 0.0),
            AcousticZone::GlassAtrium
        );
        assert_eq!(
            classify(Vec3::new(0.0, 0.2, 20.0), 0.0),
            AcousticZone::OpenStreet
        );
    }

    #[test]
    fn indoor_fallback_selects_atrium() {
        assert_eq!(
            classify(Vec3::new(0.0, 0.2, 20.0), 1.0),
            AcousticZone::GlassAtrium
        );
    }
}
