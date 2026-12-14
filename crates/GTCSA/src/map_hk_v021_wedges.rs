//! Invisible smooth collision wedges for stair flights, escalators and curb cuts.
//!
//! The visible steps stay exactly as authored (and remain bullet-penetrable destructible
//! batches).  A closed rapier3d trimesh wedge sits just below the step noses so the
//! kinematic character controller glides up the ramp instead of triggering autostep on
//! every tread.  Wedge pitch is kept inside 15°–38°, which is below the controller's
//! 46° climb limit and above the 30° slide threshold, so there is no stair-stutter and
//! no sliding back down.

use glam::Vec3;
use engine_core::MaterialKind;
use engine_physics::world::ColliderKind;
use engine_physics::{ColliderTag, HybridPhysicsWorld};

pub const WEDGE_MIN_ANGLE_DEG: f32 = 15.0;
pub const WEDGE_MAX_ANGLE_DEG: f32 = 38.0;
const WEDGE_THICKNESS: f32 = 0.45;

/// Pitch of the walk line in degrees (0 = flat).
pub fn climb_angle_deg(start: Vec3, end: Vec3) -> f32 {
    let run = Vec3::new(end.x - start.x, 0.0, end.z - start.z).length();
    if run < 1e-3 {
        return if end.y >= start.y { 90.0 } else { -90.0 };
    }
    ((end.y - start.y) / run).atan().to_degrees()
}

fn check_pitch(label: &str, start: Vec3, end: Vec3) -> f32 {
    let deg = climb_angle_deg(start, end);
    if !(WEDGE_MIN_ANGLE_DEG..=WEDGE_MAX_ANGLE_DEG).contains(&deg.abs()) {
        eprintln!(
            "[HK v0.2.1] WARNING: {label} climb pitch {:.1}° outside {WEDGE_MIN_ANGLE_DEG:.0}°–{WEDGE_MAX_ANGLE_DEG:.0}° (start={start:?} end={end:?})",
            deg.abs()
        );
    }
    deg
}

/// Adds a closed invisible wedge whose top surface runs from `start` to `end`.
/// `start`/`end` are the *visible* walk line; the collision skin is sunk by `lip`
/// so bullets still hit the destructible step meshes above it.
pub fn add_climb_wedge(
    physics: &mut HybridPhysicsWorld,
    start: Vec3,
    end: Vec3,
    width: f32,
    material: MaterialKind,
    lip: f32,
) -> f32 {
    let deg = check_pitch("stair/escalator", start, end);
    let horiz = Vec3::new(end.x - start.x, 0.0, end.z - start.z);
    let len = horiz.length();
    if len < 0.35 || width < 0.2 {
        return deg;
    }
    let fwd = horiz / len;
    let right = fwd.cross(Vec3::Y).normalize_or_zero() * (width * 0.5);
    let s = start - Vec3::Y * lip;
    let e = end - Vec3::Y * lip;
    let drop = Vec3::Y * WEDGE_THICKNESS;

    let verts = vec![
        s - right,
        s + right,
        e + right,
        e - right,
        s - right - drop,
        s + right - drop,
        e + right - drop,
        e - right - drop,
    ];
    let tris = vec![
        [0, 1, 2],
        [0, 2, 3],
        [4, 6, 5],
        [4, 7, 6],
        [0, 3, 7],
        [0, 7, 4],
        [1, 5, 6],
        [1, 6, 2],
        [0, 4, 5],
        [0, 5, 1],
        [3, 2, 6],
        [3, 6, 7],
    ];
    physics.add_static_trimesh(
        verts,
        tris,
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material,
        },
    );
    deg
}

/// Curb-cut ramp: `bottom` is the road-side foot of the curb, `outward` points towards
/// the raised pavement (XZ, auto-normalised).  Typical 0.20 m curb with a 0.45 m run
/// gives a 24° invisible ramp, keeping the kerb visually square.
pub fn add_curb_wedge(
    physics: &mut HybridPhysicsWorld,
    bottom: Vec3,
    outward: Vec3,
    width: f32,
    rise: f32,
    run: f32,
    material: MaterialKind,
) -> f32 {
    let dir = Vec3::new(outward.x, 0.0, outward.z).normalize_or_zero();
    if dir.length_squared() < 0.5 {
        return 0.0;
    }
    let top = bottom + dir * run + Vec3::Y * rise;
    check_pitch("curb cut", bottom, top);
    // Curb wedges are small; use a thin skin so the top stays flush with the pavement.
    add_climb_wedge(physics, bottom, top, width, material, 0.01)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stair_pitches_stay_inside_wedge_band() {
        // 30° LKF granite stair, 23° covered escalator, 37.9° switchback flight.
        for (rise, run) in [(6.0f32, 10.0f32), (10.6, 24.86), (3.08, 4.5)] {
            let deg = climb_angle_deg(Vec3::ZERO, Vec3::new(run, rise, 0.0));
            assert!(
                (WEDGE_MIN_ANGLE_DEG..=WEDGE_MAX_ANGLE_DEG).contains(&deg),
                "pitch {deg} outside wedge band for {rise}/{run}"
            );
        }
    }

    #[test]
    fn standard_curb_cut_is_walkable() {
        let deg = climb_angle_deg(Vec3::ZERO, Vec3::new(0.44, 0.20, 0.0));
        assert!((15.0..=38.0).contains(&deg), "curb cut pitch {deg}");
    }
}
