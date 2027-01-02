//! Frozen v0.4.0 vehicle socket schema loader and world-space entry/seat helpers.
//!
//! Sidecar JSON files live at `assets/vehicles/<kind>/<kind>.sockets.json`.
//! Coordinates are model-local right-handed (`-Z` forward, `+Y` up, metres from
//! the tyre contact patch `y = 0`).
//!
//! [`VehicleManager::seat_world_pose`], [`VehicleManager::enter_stand_world_pose`],
//! and [`VehicleManager::exit_stand_world_pose`] convert those sockets into world
//! space via `kin.pos + kin.rot * (local - rig.collision_center)`, replacing the
//! old `kin.pos + Vec3::Y * 0.85` offset that seated the player above the roof.

use std::sync::OnceLock;

use engine_physics::{BodyKinematics, HybridPhysicsWorld};
use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::{VehicleKind, VehicleManager, VehicleRig, vehicles_asset_dir};

pub const SOCKET_SCHEMA_VERSION: u32 = 1;
const EXIT_PROBE_RADIUS: f32 = 0.38;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DoorKind {
    Hinged,
    Sliding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DoorSide {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeatSocket {
    pub id: String,
    pub role: String,
    pub door_id: String,
    /// Pelvis/hip-seated position on the seat cushion (metres from tyre patch `y = 0`).
    pub seat_origin: [f32; 3],
    /// Character-facing yaw offset in model space (`PI` aligns `+Z` character forward with `-Z` nose).
    pub seat_yaw_rad: f32,
    /// Ground-deck (`y = 0`) spot where the player stands after exiting.
    pub exit_point: [f32; 3],
    /// Ground-deck (`y = 0`) approach spot beside the door before sitting.
    pub enter_stand: [f32; 3],
    #[serde(default)]
    pub handle_point: Option<[f32; 3]>,
    #[serde(default)]
    pub steering_wheel: Option<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DoorSocket {
    pub id: String,
    pub kind: DoorKind,
    pub node: String,
    pub hinge_local: [f32; 3],
    pub open_axis: [f32; 3],
    pub open_angle_rad: f32,
    #[serde(default)]
    pub slide_offset: [f32; 3],
    pub side: DoorSide,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VehicleSockets {
    pub schema_version: u32,
    pub kind: String,
    pub forward_axis: String,
    pub seats: Vec<SeatSocket>,
    pub doors: Vec<DoorSocket>,
    pub fallback_policy: String,
}

impl VehicleSockets {
    pub fn parse_json(src: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(src)
    }

    pub fn load_for_asset(asset: &str) -> Option<Self> {
        let path = vehicles_asset_dir()
            .join(asset)
            .join(format!("{asset}.sockets.json"));
        let text = std::fs::read_to_string(path).ok()?;
        Self::parse_json(&text).ok()
    }

    pub fn load_for_kind(kind: VehicleKind) -> Option<Self> {
        Self::load_for_asset(kind.asset())
    }

    pub fn driver_seat(&self) -> Option<&SeatSocket> {
        self.seats
            .iter()
            .find(|seat| seat.role == "driver" || seat.id == "driver")
            .or_else(|| self.seats.first())
    }

    pub fn door(&self, id: &str) -> Option<&DoorSocket> {
        self.doors.iter().find(|door| door.id == id)
    }

    /// Derives minimal ground-deck approach/exit and hip-seated sockets from the
    /// collision box when a sidecar `.sockets.json` is unavailable.
    pub fn box_derived_fallback(kind: VehicleKind, rig: &VehicleRig) -> Self {
        let hx = rig.collision_half.x;
        let hy = rig.collision_half.y;
        let seat_y = (rig.collision_center.y + hy * 0.12).clamp(0.32, (hy * 1.4).max(0.40));
        let stand_x = hx + 0.42;
        Self {
            schema_version: SOCKET_SCHEMA_VERSION,
            kind: kind.asset().to_string(),
            forward_axis: "-Z".to_string(),
            seats: vec![SeatSocket {
                id: "driver".to_string(),
                role: "driver".to_string(),
                door_id: "door_fl".to_string(),
                seat_origin: [-hx * 0.45, seat_y, 0.10],
                seat_yaw_rad: std::f32::consts::PI,
                exit_point: [-(stand_x + 0.04), 0.0, 0.10],
                enter_stand: [-stand_x, 0.0, 0.10],
                handle_point: Some([-hx, seat_y + 0.36, 0.0]),
                steering_wheel: Some([-hx * 0.45, seat_y + 0.32, -0.45]),
            }],
            doors: vec![
                DoorSocket {
                    id: "door_fl".to_string(),
                    kind: DoorKind::Hinged,
                    node: "door_fl".to_string(),
                    hinge_local: [-hx, seat_y + 0.15, -0.75],
                    open_axis: [0.0, 1.0, 0.0],
                    open_angle_rad: -1.05,
                    slide_offset: [0.0; 3],
                    side: DoorSide::Left,
                },
                DoorSocket {
                    id: "door_fr".to_string(),
                    kind: DoorKind::Hinged,
                    node: "door_fr".to_string(),
                    hinge_local: [hx, seat_y + 0.15, -0.75],
                    open_axis: [0.0, 1.0, 0.0],
                    open_angle_rad: 1.05,
                    slide_offset: [0.0; 3],
                    side: DoorSide::Right,
                },
            ],
            fallback_policy: "box_derived".to_string(),
        }
    }
}

fn cached_sockets() -> &'static [(VehicleKind, VehicleSockets)] {
    static CACHE: OnceLock<Vec<(VehicleKind, VehicleSockets)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        VehicleKind::ALL
            .iter()
            .filter_map(|&kind| VehicleSockets::load_for_kind(kind).map(|s| (kind, s)))
            .collect()
    })
}

/// Returns the cached sidecar `.sockets.json` for `kind`, loaded once per process.
pub fn sockets_for_kind(kind: VehicleKind) -> Option<&'static VehicleSockets> {
    cached_sockets()
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, s)| s)
}

/// Transforms a model-local socket point (origin at tyre contact patch `y = 0`)
/// into world space relative to the physics body kinematics.
#[inline]
pub fn local_to_world(kin: &BodyKinematics, rig: &VehicleRig, local: [f32; 3]) -> Vec3 {
    kin.pos + kin.rot * (Vec3::from(local) - rig.collision_center)
}

impl VehicleManager {
    /// World-space pelvis/hip-seated driver position and character-facing yaw.
    ///
    /// Uses the authored `driver` socket `seat_origin` (never `kin.pos + Vec3::Y * 0.85`).
    pub fn seat_world_pose(&self, world: &HybridPhysicsWorld, id: u32) -> Option<(Vec3, f32)> {
        let actor = self.actor(id)?;
        let kin = world.body_kinematics(actor.body)?;
        let veh_yaw = kin.rot.to_euler(glam::EulerRot::YXZ).0;
        if let Some(seat) = sockets_for_kind(actor.kind).and_then(VehicleSockets::driver_seat) {
            return Some((
                local_to_world(&kin, &actor.rig, seat.seat_origin),
                veh_yaw + seat.seat_yaw_rad,
            ));
        }
        let fallback = VehicleSockets::box_derived_fallback(actor.kind, &actor.rig);
        let seat = fallback.driver_seat()?;
        Some((
            local_to_world(&kin, &actor.rig, seat.seat_origin),
            veh_yaw + seat.seat_yaw_rad,
        ))
    }

    /// World-space road-deck (`y = 0` relative to tyre patch) spot beside the driver door.
    pub fn enter_stand_world_pose(&self, world: &HybridPhysicsWorld, id: u32) -> Option<Vec3> {
        let actor = self.actor(id)?;
        let kin = world.body_kinematics(actor.body)?;
        let local = sockets_for_kind(actor.kind)
            .and_then(VehicleSockets::driver_seat)
            .map(|seat| seat.enter_stand)
            .unwrap_or_else(|| {
                let fallback = VehicleSockets::box_derived_fallback(actor.kind, &actor.rig);
                fallback.seats[0].enter_stand
            });
        Some(local_to_world(&kin, &actor.rig, local))
    }

    /// World-space road-deck exit spot using the authored `exit_point` socket when present.
    ///
    /// Checks the driver-side socket first, then mirrors to the passenger side,
    /// and finally falls back behind the hull at tyre-contact deck height.
    pub fn exit_stand_world_pose(&self, world: &HybridPhysicsWorld, id: u32) -> Option<Vec3> {
        let actor = self.actor(id)?;
        let kin = world.body_kinematics(actor.body)?;
        let exit_local = sockets_for_kind(actor.kind)
            .and_then(VehicleSockets::driver_seat)
            .map(|seat| seat.exit_point)
            .unwrap_or_else(|| {
                let fallback = VehicleSockets::box_derived_fallback(actor.kind, &actor.rig);
                fallback.seats[0].exit_point
            });
        let left = local_to_world(&kin, &actor.rig, exit_local);
        if world.is_position_clear(left, EXIT_PROBE_RADIUS) {
            return Some(left);
        }
        let right_local = [-exit_local[0], exit_local[1], exit_local[2]];
        let right = local_to_world(&kin, &actor.rig, right_local);
        if world.is_position_clear(right, EXIT_PROBE_RADIUS) {
            return Some(right);
        }
        let rear_local = [0.0, 0.0, actor.rig.collision_half.z + 0.75];
        Some(local_to_world(&kin, &actor.rig, rear_local))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vehicles::load_vehicle_graph;

    #[test]
    fn all_sockets_json_parse_and_lie_within_hull_and_deck() {
        let expected_kinds = [
            "hk_taxi",
            "cyber_coupe",
            "police_car",
            "caiman",
            "bearcat",
            "minibus_red",
            "delivery_van",
        ];
        for name in expected_kinds {
            let kind = VehicleKind::from_asset(name)
                .unwrap_or_else(|| panic!("unknown VehicleKind asset: {name}"));
            let sockets = VehicleSockets::load_for_kind(kind)
                .unwrap_or_else(|| panic!("missing or invalid {name}.sockets.json"));
            assert_eq!(sockets.schema_version, SOCKET_SCHEMA_VERSION, "{name}");
            assert_eq!(sockets.kind, name, "{name}");
            assert_eq!(sockets.forward_axis, "-Z", "{name}");
            assert_eq!(sockets.fallback_policy, "box_derived", "{name}");
            assert!(!sockets.seats.is_empty(), "{name}: missing seats");
            assert!(!sockets.doors.is_empty(), "{name}: missing doors");

            let graph =
                load_vehicle_graph(kind).unwrap_or_else(|| panic!("failed to load {name}.glb"));
            let roof_y = graph.collision_max.y;

            for seat in &sockets.seats {
                assert!(
                    seat.seat_origin[1] > 0.0 && seat.seat_origin[1] < roof_y,
                    "{name}/{}: seat_origin.y={} must be strictly inside (0.0, {roof_y})",
                    seat.id,
                    seat.seat_origin[1]
                );
                assert!(
                    seat.enter_stand[1].abs() < 1e-4,
                    "{name}/{}: enter_stand.y={} must be at ground deck 0.0",
                    seat.id,
                    seat.enter_stand[1]
                );
                assert!(
                    seat.exit_point[1].abs() < 1e-4,
                    "{name}/{}: exit_point.y={} must be at ground deck 0.0",
                    seat.id,
                    seat.exit_point[1]
                );
                assert!(
                    sockets.door(&seat.door_id).is_some(),
                    "{name}/{}: references missing door_id {}",
                    seat.id,
                    seat.door_id
                );
            }
        }
    }

    #[test]
    fn seat_and_stand_world_poses_use_sockets_not_roof_offset() {
        let kind = VehicleKind::HkTaxi;
        let graph = load_vehicle_graph(kind).expect("hk_taxi.glb");
        let rig = VehicleRig::from_graph(&graph).expect("rig");
        let mut world = HybridPhysicsWorld::new(1.0 / 60.0);
        let mut manager = VehicleManager::new();
        let ground = Vec3::new(10.0, 2.0, -5.0);
        let id = manager.spawn(
            &mut world,
            kind,
            rig,
            ground,
            0.0,
            crate::vehicles::Occupant::Empty,
        );

        let (seat_pos, seat_yaw) = manager.seat_world_pose(&world, id).expect("seat pose");
        let kin = manager.actor(id).unwrap().body_kinematics(&world).unwrap();
        let roof_world_y = kin.pos.y - rig.collision_center.y + graph.collision_max.y;
        assert!(
            seat_pos.y > ground.y && seat_pos.y < roof_world_y,
            "seat_pos.y={} must be strictly between ground.y={} and roof_world_y={}",
            seat_pos.y,
            ground.y,
            roof_world_y
        );
        assert!(
            (seat_yaw - std::f32::consts::PI).abs() < 1e-4,
            "expected character yaw aligned with -Z nose"
        );

        let enter_pos = manager
            .enter_stand_world_pose(&world, id)
            .expect("enter stand");
        assert!(
            (enter_pos.y - ground.y).abs() < 0.08,
            "enter_pos.y={} should sit near ground.y={}",
            enter_pos.y,
            ground.y
        );
        assert!(
            enter_pos.x < ground.x - rig.collision_half.x,
            "enter stand should sit outside the left driver door"
        );

        let exit_pos = manager
            .exit_stand_world_pose(&world, id)
            .expect("exit stand");
        assert!(
            (exit_pos.y - ground.y).abs() < 0.08,
            "exit_pos.y={} should sit near ground.y={}",
            exit_pos.y,
            ground.y
        );
    }
}
