//! Drivable vehicles for v0.2.3 Workstream E.
//!
//! This module owns the gameplay side of the GTA-style driving loop:
//!
//! * [`physics`] — raycast suspension + tyre solver (4- and 6-wheel rigs),
//! * [`camera`] — spring chase camera with occlusion and speed FOV,
//! * [`prop_impact`] — street-prop momentum thresholds, solid impact damage and
//!   NPC hits,
//! * this file — the vehicle catalogue, authored wheel mounts, enter/exit doors,
//!   hull HP / dent / fire / explosion and the per-frame render pose.
//!
//! The module reuses the `v0.2.2` [`VehicleGraph`]/`VehicleRenderSet` contract:
//! nose `-Z`, tyres on `y = 0`, `wheel_<fl|fr|ml|mr|rl|rr>` steer pivots with
//! `*_spin` children and separate LOD0/LOD1/collision scenes. Wheel pivots are
//! never re-authored here: [`VehicleRig::from_graph`] copies the GLB hubs, so a
//! wheel can only move along the chassis up axis between the bump and droop
//! clamps.
//!
//! The coordinator (Workstream G) wires input, HUD and rendering; the entry
//! points it needs are [`VehicleManager`], [`VehicleKind`], [`VehicleRig`] and
//! [`VehicleActor::render_pose`].
#![allow(dead_code)]

pub mod camera;
pub mod physics;
pub mod prop_impact;
pub mod registry;

use engine_physics::{BodyKinematics, ColliderHandle, HybridPhysicsWorld, RigidBodyHandle};
use engine_physics::{ColliderKind, ColliderTag};
use glam::{Quat, Vec3};

use crate::metamap::traffic_ai::{
    AmbientTrafficPool, LaneNetwork, PhysicalTrafficBody, SweptEnvelope, TRAFFIC_LANE_PROBE_M,
    TrafficActorKind,
};
use crate::vehicle_glb::{VehicleGraph, WheelCorner};

#[allow(unused_imports)]
pub use registry::{
    PARKED_ACTIVE_BUDGET, PARKED_ACTIVE_RADIUS_M, POLICE_ACTIVE_BUDGET, ParkedSlot, PoliceSlot,
    SlotState, SpawnSource, TRAFFIC_ACTIVE_BUDGET, VehicleRegistry, VehicleSpawnSpec,
};

#[allow(unused_imports)]
pub use camera::{ChaseCamera, ChaseCameraInput, ChaseCameraShot};
#[allow(unused_imports)]
pub use physics::{
    SuspensionState, VEHICLE_GRAVITY, VehicleInput, VehicleStep, recover_vehicle,
    spawn_vehicle_body, step_raycast_vehicle,
};
#[allow(unused_imports)]
pub use prop_impact::{
    BreakableStreetProp, NpcImpact, PropImpactSound, PropSweepResult, SmashEvent, SolidImpact,
    StreetPropKind, VehicleMotion, hull_damage, npc_impact, sweep_props,
};

/// Horizontal hull-to-player range at which the enter prompt appears.
pub const DRIVE_DOOR_RANGE: f32 = 3.4;
/// Vertical window for the prompt: a player on a roof or a low quay cannot
/// enter a car parked on the street below.
pub const DRIVE_HEIGHT_RANGE: f32 = 2.2;
/// How far an interaction socket sits outside the authored hull, in metres.
/// The socket has to clear the hull *and* any solid proxy that replaces it.
pub const DOOR_SOCKET_CLEARANCE: f32 = 0.40;
/// Free-space radius a door socket needs before the prompt is offered.
pub const DOOR_PROBE_RADIUS: f32 = 0.30;
/// Radius around the player inside which a visible but hull-less ambient car
/// gets a solid proxy. Ambient traffic is drawn out to 180 m, but only cars the
/// player can actually reach need to be solid, so the streaming budget stays
/// tiny.
pub const AMBIENT_PROXY_RADIUS_M: f32 = 60.0;
/// Most ambient proxies alive at once (one fixed box each, never simulated).
pub const AMBIENT_PROXY_BUDGET: usize = 12;
/// Ambient proxy colliders use the `ColliderKind::Vehicle` tag so the capsule,
/// bullets and the drive prompt treat them exactly like a live hull. The id is
/// offset out of the `VehicleManager` range so a proxy is never mistaken for an
/// owned vehicle.
pub const PROXY_COLLIDER_ID_BASE: u32 = 0x4000_0000;

/// Collider id used by the solid proxy of one ambient car.
pub const fn proxy_collider_id(ambient_id: u64) -> u32 {
    PROXY_COLLIDER_ID_BASE | (ambient_id as u32 & 0x3FFF_FFFF)
}

/// Leaving above this speed tumbles the player and scrapes 15 health.
pub const EXIT_TUMBLE_SPEED: f32 = 12.0;
pub const EXIT_SCRAPE_DAMAGE: f32 = 15.0;
/// Seconds before the driver's door accepts a re-entry after exiting.
pub const EXIT_LOCK_SECS: f32 = 0.55;
/// Seconds an engine burns before the vehicle explodes.
pub const ENGINE_FIRE_SECS: f32 = 4.0;
/// Most dents kept per vehicle (renderer/tint budget).
pub const MAX_DENTS: usize = 8;

/// Every drivable vehicle in v0.2.3: the three authored police vehicles plus the
/// four civilian vehicles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VehicleKind {
    PatrolCar,
    Caiman,
    Bearcat,
    HkTaxi,
    MinibusRed,
    CyberCoupe,
    DeliveryVan,
}

impl VehicleKind {
    pub const ALL: [Self; 7] = [
        Self::PatrolCar,
        Self::Caiman,
        Self::Bearcat,
        Self::HkTaxi,
        Self::MinibusRed,
        Self::CyberCoupe,
        Self::DeliveryVan,
    ];

    /// Civilian vehicles added by Workstream E.
    pub const CIVILIAN: [Self; 4] = [
        Self::HkTaxi,
        Self::MinibusRed,
        Self::CyberCoupe,
        Self::DeliveryVan,
    ];

    pub const fn asset(self) -> &'static str {
        match self {
            Self::PatrolCar => "police_car",
            Self::Caiman => "caiman",
            Self::Bearcat => "bearcat",
            Self::HkTaxi => "hk_taxi",
            Self::MinibusRed => "minibus_red",
            Self::CyberCoupe => "cyber_coupe",
            Self::DeliveryVan => "delivery_van",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::PatrolCar => "PATROL CAR",
            Self::Caiman => "CAIMAN MRAP",
            Self::Bearcat => "BEARCAT",
            Self::HkTaxi => "HK TAXI",
            Self::MinibusRed => "RED MINIBUS",
            Self::CyberCoupe => "CYBER COUPE",
            Self::DeliveryVan => "DELIVERY VAN",
        }
    }

    pub const fn is_emergency(self) -> bool {
        matches!(self, Self::PatrolCar | Self::Caiman | Self::Bearcat)
    }

    /// Maps an `assets/vehicles/*` archetype id (`vehicles_manifest.json` /
    /// metamap `allowed_archetypes`) to a drivable kind.
    pub fn from_asset(asset: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.asset() == asset)
    }

    /// Hull hit points (small arms + crashes). Heavy armour soaks more.
    pub const fn max_hp(self) -> f32 {
        match self {
            Self::PatrolCar => 320.0,
            Self::Caiman => 1_250.0,
            Self::Bearcat => 950.0,
            Self::HkTaxi => 260.0,
            Self::MinibusRed => 420.0,
            Self::CyberCoupe => 240.0,
            Self::DeliveryVan => 480.0,
        }
    }

    /// Explosion radius and damage once the hull burns out.
    pub const fn explosion(self) -> (f32, f32) {
        match self {
            Self::PatrolCar => (6.5, 160.0),
            Self::Caiman => (8.0, 220.0),
            Self::Bearcat => (7.5, 200.0),
            Self::HkTaxi => (5.5, 140.0),
            Self::MinibusRed => (6.0, 170.0),
            Self::CyberCoupe => (5.0, 130.0),
            Self::DeliveryVan => (6.5, 160.0),
        }
    }

    /// Handling data. Masses, spring rates and top speeds follow the roadmap:
    /// the coupe is the fast drifter, the vans are heavy momentum ploughs and
    /// the Caiman is a 6-wheel armour brick.
    pub const fn handling(self) -> VehicleHandlingSpec {
        match self {
            Self::PatrolCar => VehicleHandlingSpec {
                mass_kg: 1_680.0,
                spring_k: 30_000.0,
                damper_c: 3_800.0,
                engine_force: 12_000.0,
                brake_force: 17_000.0,
                max_speed_mps: 31.0,
                max_steer_rad: 0.56,
                front_lateral_grip: 9.5,
                rear_lateral_grip: 10.2,
                max_bump: 0.12,
                max_droop: 0.10,
            },
            Self::Caiman => VehicleHandlingSpec {
                mass_kg: 5_200.0,
                spring_k: 52_000.0,
                damper_c: 6_500.0,
                engine_force: 16_000.0,
                brake_force: 26_000.0,
                max_speed_mps: 22.0,
                max_steer_rad: 0.48,
                front_lateral_grip: 9.0,
                rear_lateral_grip: 9.6,
                max_bump: 0.16,
                max_droop: 0.14,
            },
            Self::Bearcat => VehicleHandlingSpec {
                mass_kg: 4_700.0,
                spring_k: 46_000.0,
                damper_c: 6_000.0,
                engine_force: 14_500.0,
                brake_force: 23_000.0,
                max_speed_mps: 24.0,
                max_steer_rad: 0.50,
                front_lateral_grip: 9.2,
                rear_lateral_grip: 9.8,
                max_bump: 0.15,
                max_droop: 0.13,
            },
            Self::HkTaxi => VehicleHandlingSpec {
                mass_kg: 1_450.0,
                spring_k: 28_000.0,
                damper_c: 3_500.0,
                engine_force: 10_500.0,
                brake_force: 16_000.0,
                max_speed_mps: 28.0,
                max_steer_rad: 0.56,
                front_lateral_grip: 9.8,
                rear_lateral_grip: 10.5,
                max_bump: 0.11,
                max_droop: 0.09,
            },
            Self::MinibusRed => VehicleHandlingSpec {
                mass_kg: 3_200.0,
                spring_k: 40_000.0,
                damper_c: 5_200.0,
                engine_force: 12_500.0,
                brake_force: 22_000.0,
                max_speed_mps: 24.0,
                max_steer_rad: 0.50,
                front_lateral_grip: 8.8,
                rear_lateral_grip: 9.4,
                max_bump: 0.12,
                max_droop: 0.10,
            },
            Self::CyberCoupe => VehicleHandlingSpec {
                mass_kg: 1_320.0,
                spring_k: 34_000.0,
                damper_c: 4_200.0,
                engine_force: 13_500.0,
                brake_force: 17_000.0,
                max_speed_mps: 34.0,
                max_steer_rad: 0.52,
                // Rear grip intentionally lower: the coupe is the drift car.
                front_lateral_grip: 10.5,
                rear_lateral_grip: 8.8,
                max_bump: 0.09,
                max_droop: 0.08,
            },
            Self::DeliveryVan => VehicleHandlingSpec {
                mass_kg: 2_800.0,
                spring_k: 38_000.0,
                damper_c: 5_000.0,
                engine_force: 11_000.0,
                brake_force: 20_000.0,
                max_speed_mps: 23.0,
                max_steer_rad: 0.52,
                front_lateral_grip: 9.0,
                rear_lateral_grip: 9.2,
                max_bump: 0.14,
                max_droop: 0.12,
            },
        }
    }
}

/// Tuning that does not depend on the authored model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleHandlingSpec {
    pub mass_kg: f32,
    pub spring_k: f32,
    pub damper_c: f32,
    pub engine_force: f32,
    pub brake_force: f32,
    pub max_speed_mps: f32,
    pub max_steer_rad: f32,
    pub front_lateral_grip: f32,
    pub rear_lateral_grip: f32,
    /// Metres the tyre may rise into the arch (compression clamp).
    pub max_bump: f32,
    /// Metres the tyre may hang below the authored mount (droop clamp).
    pub max_droop: f32,
}

impl VehicleHandlingSpec {
    /// Suspension compression at rest under the vehicle's own weight.
    pub fn static_compression(&self, wheel_count: usize) -> f32 {
        self.mass_kg * VEHICLE_GRAVITY / (wheel_count.max(1) as f32 * self.spring_k)
    }
}

/// Authored wheel mounts and hull size, copied from the GLB `VehicleGraph`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleRig {
    /// Collision proxy half size.
    pub collision_half: Vec3,
    /// Collision proxy centre in model space (the body origin).
    pub collision_center: Vec3,
    pub wheel_radius: f32,
    /// Hub positions relative to the body origin, indexed by [`WheelCorner`].
    pub mounts: [Vec3; 6],
    pub active: [bool; 6],
    wheel_count: u8,
}

impl VehicleRig {
    /// Builds a rig from a parsed vehicle GLB. Returns `None` when the document
    /// has no usable wheels or collision proxy.
    pub fn from_graph(graph: &VehicleGraph) -> Option<Self> {
        let collision_min = graph.collision_min;
        let collision_max = graph.collision_max;
        let center = (collision_min + collision_max) * 0.5;
        let half = (collision_max - collision_min) * 0.5;
        if half.min_element() <= 0.05 || !half.is_finite() {
            return None;
        }
        let mut mounts = [Vec3::ZERO; 6];
        let mut active = [false; 6];
        let mut wheel_radius: f32 = 0.0;
        let mut count = 0u8;
        for wheel in &graph.wheels {
            let index = wheel.corner.index();
            mounts[index] = wheel.hub - center;
            active[index] = true;
            count += 1;
            let radius = if wheel.radius > 0.05 {
                wheel.radius
            } else {
                wheel.hub.y.max(0.1)
            };
            wheel_radius = wheel_radius.max(radius);
        }
        if count < 4 || wheel_radius <= 0.05 {
            return None;
        }
        Some(Self {
            collision_half: half,
            collision_center: center,
            wheel_radius,
            mounts,
            active,
            wheel_count: count,
        })
    }

    pub const fn wheel_count(&self) -> u8 {
        self.wheel_count
    }

    pub fn wheels_active_count(&self) -> usize {
        self.active.iter().filter(|active| **active).count()
    }

    pub fn mount(&self, corner: WheelCorner) -> Vec3 {
        self.mounts[corner.index()]
    }

    /// Hub height above the ground with zero suspension displacement.
    pub fn static_hub_height(&self) -> f32 {
        self.collision_center.y + self.mounts[WheelCorner::FrontLeft.index()].y
    }
}

/// Directory holding the committed vehicle GLBs, resolved against the runtime
/// bundle root (packaged builds ship `assets/` beside the executable).
pub fn vehicles_asset_dir() -> std::path::PathBuf {
    crate::runtime_paths::asset_path("assets/vehicles")
}

/// Loads and parses the committed GLB for a vehicle kind.
pub fn load_vehicle_graph(kind: VehicleKind) -> Option<VehicleGraph> {
    let dir = vehicles_asset_dir().join(kind.asset());
    VehicleGraph::parse(&dir.join(format!("{}.glb", kind.asset())))
}

pub fn load_vehicle_rig(kind: VehicleKind) -> Option<VehicleRig> {
    VehicleRig::from_graph(&load_vehicle_graph(kind)?)
}

/// Who is behind the wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Occupant {
    Empty,
    /// Parked / stopped AI civilian: the player can carjack it.
    Civilian,
    /// Dispatched police unit (`unit_id`) still owned by the route planner. It
    /// is not enterable until it dismounts and hands back `Empty`.
    Ai(u32),
    Player,
}

/// One accumulated hull dent in model space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dent {
    pub local: Vec3,
    pub severity: f32,
}

/// Render pose for one vehicle (before the world transform).
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleRenderPose {
    pub steer: f32,
    pub spin: f32,
    /// Per-corner suspension travel along the chassis up axis, indexed by
    /// [`WheelCorner`]. Zero at rest, positive on bump.
    pub travel: [f32; 6],
    pub lod: u8,
    pub beacon: [f32; 2],
    pub lamps: f32,
}

/// One live vehicle.
pub struct VehicleActor {
    pub id: u32,
    pub kind: VehicleKind,
    pub rig: VehicleRig,
    pub spec: VehicleHandlingSpec,
    pub body: RigidBodyHandle,
    pub collider: ColliderHandle,
    pub occupant: Occupant,
    pub wheels: SuspensionState,
    pub hp: f32,
    pub dents: Vec<Dent>,
    /// Engine burning; explodes when the timer reaches zero.
    pub destroyed: bool,
    pub fire_secs: f32,
    /// Fire notification already queued for the host.
    pub fire_reported: bool,
    pub exploded: bool,
    pub lights_on: bool,
    pub siren_on: bool,
    /// Seconds of horn still playing (host audio).
    pub horn_secs: f32,
    pub last_speed: f32,
    /// Blocks re-entry right after a door exit.
    pub door_lock_secs: f32,
}

impl VehicleActor {
    pub fn max_hp(&self) -> f32 {
        self.kind.max_hp()
    }

    pub fn is_drivable(&self) -> bool {
        !self.destroyed && self.door_lock_secs <= 0.0
    }

    pub fn body_kinematics(&self, world: &HybridPhysicsWorld) -> Option<BodyKinematics> {
        world.body_kinematics(self.body)
    }

    /// Driver door world position: front-left flank, [`DOOR_SOCKET_CLEARANCE`]
    /// out from the hull.
    pub fn driver_door(&self, kin: &BodyKinematics) -> Vec3 {
        door_sockets(kin.pos, kin.rot, self.rig.collision_half)[0]
    }

    /// Both interaction sockets (`[driver, passenger]`) of a hull.
    pub fn door_sockets(&self, kin: &BodyKinematics) -> [Vec3; 2] {
        door_sockets(kin.pos, kin.rot, self.rig.collision_half)
    }

    /// Tyre-contact deck height: the surface this hull is parked on.
    pub fn deck_y(&self, kin: &BodyKinematics) -> f32 {
        kin.pos.y - self.rig.collision_half.y
    }

    /// Nearest door socket the on-foot player can actually stand at.
    ///
    /// The socket has to be free space (not buried in a wall, a kerb or another
    /// hull) and inside [`DRIVE_DOOR_RANGE`] of the player, so the prompt only
    /// appears where entering is possible.
    pub fn reachable_door(
        &self,
        world: &HybridPhysicsWorld,
        kin: &BodyKinematics,
        player: Vec3,
    ) -> Option<Vec3> {
        let mut best: Option<(f32, Vec3)> = None;
        for door in self.door_sockets(kin) {
            if !world.is_position_clear(door, DOOR_PROBE_RADIUS) {
                continue;
            }
            let distance = Vec3::new(door.x, player.y, door.z)
                .distance(Vec3::new(player.x, player.y, player.z));
            if distance > DRIVE_DOOR_RANGE {
                continue;
            }
            if best.is_none_or(|(nearest, _)| distance < nearest) {
                best = Some((distance, door));
            }
        }
        best.map(|(_, door)| door)
    }

    /// Horizontal distance from `player` to the vehicle footprint, in metres
    /// (`0` while standing over the hull). The vertical term is handled apart so
    /// a tall van's collider centre cannot hide a player standing beside it.
    pub fn hull_distance_xz(&self, kin: &BodyKinematics, player: Vec3) -> f32 {
        let half = self.rig.collision_half;
        let local = kin.rot.inverse() * (player - kin.pos);
        let dx = (local.x.abs() - half.x).max(0.0);
        let dz = (local.z.abs() - half.z).max(0.0);
        (dx * dx + dz * dz).sqrt()
    }

    /// Horn / siren blink phase for the renderer, driven by a host clock.
    pub fn siren_beacon(phase: f32) -> [f32; 2] {
        if (phase * 2.4) % 2.0 < 1.0 {
            [1.0, 0.05]
        } else {
            [0.05, 1.0]
        }
    }

    /// Render pose for `lod`; non-front wheel spin is taken from the rear axle
    /// when the handbrake locks the rears.
    pub fn render_pose(&self, lod: u8, siren_phase: f32) -> VehicleRenderPose {
        let front = WheelCorner::FrontLeft.index();
        let rear = WheelCorner::RearLeft.index();
        let spin = if self.wheels.contact[rear] {
            self.wheels.spin_angle[rear]
        } else {
            self.wheels.spin_angle[front]
        };
        VehicleRenderPose {
            steer: self.wheels.steer,
            spin,
            travel: self.wheels.travel,
            lod: lod.min(1),
            beacon: if self.siren_on {
                Self::siren_beacon(siren_phase)
            } else {
                [0.0, 0.0]
            },
            lamps: if self.lights_on { 1.0 } else { 0.0 },
        }
    }

    /// Applies a sold collision. Returns `true` when this hit started the fire.
    pub fn apply_solid_impact(&mut self, kin: &BodyKinematics, impact: &SolidImpact) -> bool {
        if impact.damage <= 0.0 || self.destroyed {
            return false;
        }
        self.hp = (self.hp - impact.damage).max(0.0);
        let local = kin.rot.inverse() * (impact.point - kin.pos);
        let severity = (impact.damage / 200.0).clamp(0.05, 1.0);
        if self.dents.len() < MAX_DENTS {
            self.dents.push(Dent { local, severity });
        } else if let Some(oldest) = self.dents.first_mut() {
            if severity > oldest.severity {
                *oldest = Dent { local, severity };
            }
        }
        if self.hp <= 0.0 {
            self.destroyed = true;
            self.fire_secs = ENGINE_FIRE_SECS;
            self.fire_reported = false;
            self.siren_on = false;
            return true;
        }
        false
    }

    /// Small-arms or explosion damage.
    pub fn apply_damage(&mut self, amount: f32) -> bool {
        if amount <= 0.0 || self.destroyed {
            return false;
        }
        self.hp = (self.hp - amount).max(0.0);
        if self.hp <= 0.0 {
            self.destroyed = true;
            self.fire_secs = ENGINE_FIRE_SECS;
            self.fire_reported = false;
            self.siren_on = false;
            return true;
        }
        false
    }

    /// Advances the fire timer. Returns `(radius, damage)` on the tick the hull
    /// goes up.
    pub fn tick_damage(&mut self, dt: f32) -> Option<(f32, f32)> {
        if !self.destroyed || self.exploded {
            return None;
        }
        self.fire_secs = (self.fire_secs - dt).max(0.0);
        if self.fire_secs > 0.0 {
            return None;
        }
        self.exploded = true;
        Some(self.kind.explosion())
    }

    /// Traffic-authority view of this hull. `lane` comes from the registry
    /// projection, and `center` is the tyre-contact ground point so the
    /// occupancy envelope sits on the lane rather than on the collider centre.
    pub fn traffic_body(
        &self,
        kin: &BodyKinematics,
        lane: Option<(u32, f32)>,
    ) -> PhysicalTrafficBody {
        PhysicalTrafficBody {
            vehicle_id: self.id,
            center: Vec3::new(kin.pos.x, kin.pos.y - self.rig.collision_half.y, kin.pos.z),
            yaw: kin.rot.to_euler(glam::EulerRot::YXZ).0,
            half_length_m: self.rig.collision_half.z,
            half_width_m: self.rig.collision_half.x,
            height_m: self.rig.collision_half.y * 2.0,
            speed_mps: kin.linvel.length(),
            lane,
        }
    }

    /// World-space hull box for the low-speed contact resolver.
    pub fn hull_box(&self, kin: &BodyKinematics) -> physics::HullBox {
        physics::HullBox::new(kin.pos, self.rig.collision_half)
    }
}

/// Where the player is placed when leaving a vehicle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExitPlacement {
    pub vehicle_id: u32,
    pub position: Vec3,
    pub tumble: bool,
    pub scrape_damage: f32,
}

/// HUD prompt for the nearest empty driver door.
#[derive(Clone, Debug, PartialEq)]
pub struct DrivePrompt {
    pub vehicle_id: u32,
    pub kind: VehicleKind,
    pub door: Vec3,
    pub prompt: String,
}

/// Host-facing notification queue (G drains and maps it to audio/HUD/heat).
#[derive(Clone, Debug, PartialEq)]
pub enum VehicleEvent {
    Entered {
        id: u32,
        kind: VehicleKind,
    },
    Exited(ExitPlacement),
    CivilianEjected {
        id: u32,
        kind: VehicleKind,
        position: Vec3,
        wanted_heat: u32,
    },
    EngineFire {
        id: u32,
        kind: VehicleKind,
        position: Vec3,
        seconds: f32,
    },
    Exploded {
        id: u32,
        kind: VehicleKind,
        position: Vec3,
        radius: f32,
        damage: f32,
    },
    Dent {
        id: u32,
        kind: VehicleKind,
        position: Vec3,
        severity: f32,
        damage: f32,
    },
    SmashedProp(SmashEvent),
    HitNpc {
        id: u32,
        kind: VehicleKind,
        impact: NpcImpact,
    },
    Horn {
        id: u32,
    },
}

/// Drivable kind the ambient renderer uses for one traffic archetype.
pub fn vehicle_kind_for(archetype: crate::metamap::traffic_ai::AmbientArchetype) -> VehicleKind {
    use crate::metamap::traffic_ai::AmbientArchetype;
    match archetype {
        AmbientArchetype::Taxi => VehicleKind::HkTaxi,
        AmbientArchetype::MinibusRed => VehicleKind::MinibusRed,
        AmbientArchetype::CyberCoupe => VehicleKind::CyberCoupe,
        AmbientArchetype::DeliveryVan => VehicleKind::DeliveryVan,
    }
}

/// Teleports a fixed hull (proxy or authored cover) to `center`/`yaw`.
fn set_static_hull_pose(
    world: &mut HybridPhysicsWorld,
    collider: ColliderHandle,
    center: Vec3,
    yaw: f32,
) {
    let Some(body) = world
        .inner
        .colliders
        .get(collider)
        .and_then(|collider| collider.parent())
    else {
        return;
    };
    world.reset_body_pose(body, center, Quat::from_rotation_y(yaw));
}

/// Interaction sockets of one chassis pose: `[driver left, passenger right]`.
/// Nose is `-Z`, so the driver sits on the left flank (`-right`) and the socket
/// is authored just outside the collision box, never inside it.
pub fn door_sockets(pos: Vec3, rot: Quat, half: Vec3) -> [Vec3; 2] {
    let right = rot * Vec3::X;
    let forward = rot * Vec3::NEG_Z;
    let up = rot * Vec3::Y;
    [-1.0f32, 1.0].map(|side| {
        pos + right * side * (half.x + DOOR_SOCKET_CLEARANCE) - forward * (half.z * 0.18)
            + up * 0.55
    })
}

/// Slab test of a world-space segment against a body-local box.
///
/// Returns `(t, point)` with `t` in `0..=1` along `from → to`.
fn segment_hits_box(
    from: Vec3,
    to: Vec3,
    center: Vec3,
    rot: Quat,
    half: Vec3,
) -> Option<(f32, Vec3)> {
    let inv = rot.inverse();
    let local_from = inv * (from - center);
    let local_to = inv * (to - center);
    let delta = local_to - local_from;
    let mut t_min = 0.0f32;
    let mut t_max = 1.0f32;
    for axis in 0..3 {
        let origin = local_from[axis];
        let direction = delta[axis];
        let extent = half[axis];
        if direction.abs() < 1e-6 {
            if origin < -extent || origin > extent {
                return None;
            }
            continue;
        }
        let t1 = (-extent - origin) / direction;
        let t2 = (extent - origin) / direction;
        let (near, far) = if t1 < t2 { (t1, t2) } else { (t2, t1) };
        t_min = t_min.max(near);
        t_max = t_max.min(far);
        if t_min > t_max {
            return None;
        }
    }
    Some((t_min, from + (to - from) * t_min))
}

/// One solid collision proxy standing in for a visible car that has no physics
/// hull yet.
///
/// Ambient traffic is drawn from lane samples and never simulated, so without a
/// proxy the on-foot capsule walks straight through a taxi it can see. The proxy
/// is a single fixed box with the same extents the physical hull will use, so
/// promoting the car (carjack) swaps one solid for the other without changing
/// what the capsule touches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidProxy {
    /// Pool id of the ambient car this box stands for.
    pub ambient_id: u64,
    pub collider: ColliderHandle,
    pub half: Vec3,
    pub center: Vec3,
    pub yaw: f32,
}

/// An ambient car the on-foot player can reach and carjack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbientDriveCandidate {
    pub ambient_id: u64,
    pub kind: VehicleKind,
    pub door: Vec3,
    pub position: Vec3,
    pub yaw: f32,
    pub distance: f32,
}

/// Owns every spawned vehicle, the active driver and the event queue.
#[derive(Default)]
pub struct VehicleManager {
    pub actors: Vec<VehicleActor>,
    pub driven: Option<u32>,
    pub events: Vec<VehicleEvent>,
    next_id: u32,
    /// Solid stand-ins for the visible ambient cars around the player.
    proxies: Vec<SolidProxy>,
    /// Authored rigs, parsed once per kind (the proxy box is derived from them).
    rig_cache: Vec<(VehicleKind, VehicleRig)>,
    /// Host clock used for siren blink phase.
    pub siren_clock: f32,
}

impl VehicleManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn(
        &mut self,
        world: &mut HybridPhysicsWorld,
        kind: VehicleKind,
        rig: VehicleRig,
        ground: Vec3,
        yaw: f32,
        occupant: Occupant,
    ) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        let spec = kind.handling();
        let (body, collider) = spawn_vehicle_body(world, &rig, &spec, ground, yaw, id);
        let hp = kind.max_hp();
        self.actors.push(VehicleActor {
            id,
            kind,
            rig,
            spec,
            body,
            collider,
            occupant,
            wheels: SuspensionState::default(),
            hp,
            dents: Vec::new(),
            destroyed: false,
            fire_secs: 0.0,
            fire_reported: false,
            exploded: false,
            lights_on: true,
            siren_on: kind.is_emergency(),
            horn_secs: 0.0,
            last_speed: 0.0,
            door_lock_secs: 0.0,
        });
        id
    }

    pub fn actor(&self, id: u32) -> Option<&VehicleActor> {
        self.actors.iter().find(|actor| actor.id == id)
    }

    /// Removes one vehicle and its rapier body/collider (registry hand-off).
    pub fn despawn(&mut self, world: &mut HybridPhysicsWorld, id: u32) -> bool {
        let Some(index) = self.actors.iter().position(|actor| actor.id == id) else {
            return false;
        };
        let actor = self.actors.remove(index);
        world.remove_body(actor.body);
        world.remove_collider(actor.collider);
        if self.driven == Some(id) {
            self.driven = None;
        }
        true
    }

    pub fn actor_mut(&mut self, id: u32) -> Option<&mut VehicleActor> {
        self.actors.iter_mut().find(|actor| actor.id == id)
    }

    // -----------------------------------------------------------------------
    // Solid proxies for visible cars without a hull
    // -----------------------------------------------------------------------

    /// Solid proxies currently standing in for hull-less cars.
    pub fn proxies(&self) -> &[SolidProxy] {
        &self.proxies
    }

    pub fn proxy_count(&self) -> usize {
        self.proxies.len()
    }

    pub fn proxy_for_ambient(&self, ambient_id: u64) -> Option<&SolidProxy> {
        self.proxies
            .iter()
            .find(|proxy| proxy.ambient_id == ambient_id)
    }

    /// Authored rig for `kind`, parsed at most once per manager.
    pub fn rig_for(&mut self, kind: VehicleKind) -> Option<VehicleRig> {
        if let Some((_, rig)) = self.rig_cache.iter().find(|(cached, _)| *cached == kind) {
            return Some(*rig);
        }
        let rig = load_vehicle_rig(kind)?;
        self.rig_cache.push((kind, rig));
        Some(rig)
    }

    /// Gives every visible ambient car near the player a solid proxy, follows
    /// the moving ones and releases the ones that streamed out.
    ///
    /// This is the only "simulation" a hull-less car gets: one fixed box, no
    /// suspension, no tyre solver and no lane logic. Cars farther than
    /// [`AMBIENT_PROXY_RADIUS_M`] keep their shared traffic reservation only, so
    /// the city fleet is never simulated just to be walk-into-able.
    pub fn sync_ambient_proxies(
        &mut self,
        world: &mut HybridPhysicsWorld,
        net: &LaneNetwork,
        pool: &AmbientTrafficPool,
        focus: Vec3,
    ) -> usize {
        let mut desired: Vec<(f32, u64, Vec3, f32, Vec3)> = Vec::new();
        for car in pool.vehicles() {
            let Some(position) = pool.vehicle_position(net, car) else {
                continue;
            };
            let distance = Vec3::new(position.x, focus.y, position.z)
                .distance(Vec3::new(focus.x, focus.y, focus.z));
            if distance > AMBIENT_PROXY_RADIUS_M {
                continue;
            }
            let Some(lane) = net.lane(car.lane) else {
                continue;
            };
            let Some(rig) = self.rig_for(vehicle_kind_for(car.archetype)) else {
                continue;
            };
            let half = rig.collision_half;
            desired.push((
                distance,
                car.id,
                Vec3::new(position.x, position.y + half.y, position.z),
                lane.yaw(),
                half,
            ));
        }
        desired.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        desired.truncate(AMBIENT_PROXY_BUDGET);

        // Stream out first, so a proxy can never outlive the car it stands for.
        self.proxies.retain(|proxy| {
            let keep = desired
                .iter()
                .any(|(_, ambient_id, ..)| *ambient_id == proxy.ambient_id);
            if !keep {
                world.remove_collider(proxy.collider);
            }
            keep
        });

        for (_, ambient_id, center, yaw, half) in desired {
            if let Some(proxy) = self
                .proxies
                .iter_mut()
                .find(|proxy| proxy.ambient_id == ambient_id)
            {
                if proxy.center.distance(center) > 1e-4 || (proxy.yaw - yaw).abs() > 1e-4 {
                    set_static_hull_pose(world, proxy.collider, center, yaw);
                    proxy.center = center;
                    proxy.yaw = yaw;
                    proxy.half = half;
                }
                continue;
            }
            let collider = world.add_static_box(
                center,
                half,
                ColliderTag {
                    kind: ColliderKind::Vehicle,
                    id: proxy_collider_id(ambient_id),
                    material: engine_core::MaterialKind::Metal,
                },
            );
            set_static_hull_pose(world, collider, center, yaw);
            self.proxies.push(SolidProxy {
                ambient_id,
                collider,
                half,
                center,
                yaw,
            });
        }
        self.proxies.len()
    }

    /// Releases one ambient car's proxy. Called by the promotion path in the
    /// same call that inserts the physical hull.
    pub fn release_ambient_proxy(
        &mut self,
        world: &mut HybridPhysicsWorld,
        ambient_id: u64,
    ) -> bool {
        let Some(index) = self
            .proxies
            .iter()
            .position(|proxy| proxy.ambient_id == ambient_id)
        else {
            return false;
        };
        let proxy = self.proxies.remove(index);
        world.remove_collider(proxy.collider);
        true
    }

    /// Drops every proxy (mode restart / world rebuild).
    pub fn clear_proxies(&mut self, world: &mut HybridPhysicsWorld) {
        for proxy in self.proxies.drain(..) {
            world.remove_collider(proxy.collider);
        }
    }

    /// Nearest visible ambient car the on-foot player can carjack: same deck,
    /// inside [`DRIVE_DOOR_RANGE`] of a door socket that is free space.
    ///
    /// The rules live here (not in the host) so the ambient fallback can never
    /// reach a car through a wall, from a deck above it, or from too far away.
    pub fn ambient_drive_candidate(
        &self,
        world: &HybridPhysicsWorld,
        net: &LaneNetwork,
        pool: &AmbientTrafficPool,
        player: Vec3,
    ) -> Option<AmbientDriveCandidate> {
        let mut best: Option<AmbientDriveCandidate> = None;
        for car in pool.vehicles() {
            let Some(position) = pool.vehicle_position(net, car) else {
                continue;
            };
            if (player.y - position.y).abs() > DRIVE_HEIGHT_RANGE {
                continue;
            }
            let Some(lane) = net.lane(car.lane) else {
                continue;
            };
            let half = Vec3::new(
                car.archetype.half_width_m(),
                car.archetype.height_m() * 0.5,
                car.archetype.length_m() * 0.5,
            );
            let rot = Quat::from_rotation_y(lane.yaw());
            let center = Vec3::new(position.x, position.y + half.y, position.z);
            let Some(door) = door_sockets(center, rot, half)
                .into_iter()
                .filter(|door| world.is_position_clear(*door, DOOR_PROBE_RADIUS))
                .map(|door| {
                    let distance = Vec3::new(door.x, player.y, door.z)
                        .distance(Vec3::new(player.x, player.y, player.z));
                    (distance, door)
                })
                .filter(|(distance, _)| *distance <= DRIVE_DOOR_RANGE)
                .min_by(|a, b| a.0.total_cmp(&b.0))
            else {
                continue;
            };
            let candidate = AmbientDriveCandidate {
                ambient_id: car.id,
                kind: vehicle_kind_for(car.archetype),
                door: door.1,
                position,
                yaw: lane.yaw(),
                distance: door.0,
            };
            if best.is_none_or(|best| candidate.distance < best.distance) {
                best = Some(candidate);
            }
        }
        best
    }

    pub fn take_events(&mut self) -> Vec<VehicleEvent> {
        std::mem::take(&mut self.events)
    }

    /// Nearest empty (or civilian) car whose hull is within
    /// [`DRIVE_DOOR_RANGE`] of a reachable door socket and whose deck is on the
    /// player's level. `[E]` and `[F]` both enter.
    pub fn drive_prompt(
        &self,
        world: &HybridPhysicsWorld,
        player_pos: Vec3,
    ) -> Option<DrivePrompt> {
        let mut best: Option<(f32, DrivePrompt)> = None;
        for actor in &self.actors {
            if matches!(actor.occupant, Occupant::Player | Occupant::Ai(_)) || !actor.is_drivable()
            {
                continue;
            }
            let Some(kin) = actor.body_kinematics(world) else {
                continue;
            };
            // Same level only: a car parked under a flyover is not enterable
            // from the deck seven metres above it.
            if (player_pos.y - actor.deck_y(&kin)).abs() > DRIVE_HEIGHT_RANGE {
                continue;
            }
            // Horizontal hull gap, not the 3-D distance to one door point: the
            // passenger side is as valid an entry as the driver side.
            let gap = actor.hull_distance_xz(&kin, player_pos);
            if gap > DRIVE_DOOR_RANGE {
                continue;
            }
            let Some(door) = actor.reachable_door(world, &kin, player_pos) else {
                continue;
            };
            let prompt = DrivePrompt {
                vehicle_id: actor.id,
                kind: actor.kind,
                door,
                prompt: format!("[E] DRIVE {}", actor.kind.label()),
            };
            if best.as_ref().is_none_or(|(best, _)| gap < *best) {
                best = Some((gap, prompt));
            }
        }
        best.map(|(_, prompt)| prompt)
    }

    /// Enters the nearest drivable vehicle. A civilian driver is ejected onto
    /// the pavement and reports `+1★` wanted heat.
    pub fn enter_nearest(&mut self, world: &HybridPhysicsWorld, player_pos: Vec3) -> Option<u32> {
        let prompt = self.drive_prompt(world, player_pos)?;
        let id = prompt.vehicle_id;
        let (kind, was_civilian) = {
            let actor = self.actor(id)?;
            (actor.kind, actor.occupant == Occupant::Civilian)
        };
        if was_civilian {
            let position = prompt.door + Vec3::Y * 0.5;
            self.events.push(VehicleEvent::CivilianEjected {
                id,
                kind,
                position,
                wanted_heat: 1,
            });
        }
        let actor = self.actor_mut(id)?;
        actor.occupant = Occupant::Player;
        actor.door_lock_secs = 0.0;
        self.driven = Some(id);
        self.events.push(VehicleEvent::Entered { id, kind });
        Some(id)
    }

    /// Leaves the driven vehicle at the left door, or the right door when the
    /// pavement side is blocked. Jumping out above 12 m/s tumble-rolls the
    /// player for 15 scrape damage and lets the car coast on.
    pub fn exit_driven(
        &mut self,
        world: &HybridPhysicsWorld,
        _player_pos: Vec3,
    ) -> Option<ExitPlacement> {
        let id = self.driven?;
        let actor = self.actor_mut(id)?;
        let kin = world.body_kinematics(actor.body)?;
        let speed = kin.linvel.length();
        let half = actor.rig.collision_half;
        let left = kin.pos - kin.right() * (half.x + 0.72) + kin.up() * 0.55;
        let right = kin.pos + kin.right() * (half.x + 0.72) + kin.up() * 0.55;
        let probe = |point: Vec3| world.is_position_clear(point, 0.38);
        let mut position = left;
        if !probe(left) {
            if probe(right) {
                position = right;
            } else {
                // Both sides blocked: place the player behind the car, still
                // outside the hull.
                position = kin.pos - kin.forward() * (half.z + 0.75) + kin.up() * 0.55;
            }
        }
        let tumble = speed > EXIT_TUMBLE_SPEED;
        let placement = ExitPlacement {
            vehicle_id: id,
            position,
            tumble,
            scrape_damage: if tumble { EXIT_SCRAPE_DAMAGE } else { 0.0 },
        };
        actor.occupant = Occupant::Empty;
        actor.siren_on = false;
        actor.door_lock_secs = EXIT_LOCK_SECS;
        self.driven = None;
        self.events.push(VehicleEvent::Exited(placement));
        Some(placement)
    }

    /// Steps every vehicle's suspension and tyre solver. The driven vehicle uses
    /// `input`; empty / AI vehicles coast with neutral input.
    pub fn step(&mut self, world: &mut HybridPhysicsWorld, dt: f32, input: VehicleInput) {
        self.siren_clock += dt;
        for index in 0..self.actors.len() {
            let (rig, spec, body, id, driven, destroyed) = {
                let actor = &self.actors[index];
                (
                    actor.rig,
                    actor.spec,
                    actor.body,
                    actor.id,
                    self.driven == Some(actor.id),
                    actor.destroyed,
                )
            };
            let wheel_input = if driven && !destroyed {
                input
            } else {
                VehicleInput::NEUTRAL
            };
            let mut wheels = self.actors[index].wheels;
            let signed_speed_before = self.actors[index].last_speed;
            let speed_before = signed_speed_before.abs();
            let step = step_raycast_vehicle(world, body, &rig, &spec, wheel_input, dt, &mut wheels);
            let mut events = Vec::new();
            {
                let actor = &mut self.actors[index];
                actor.wheels = wheels;
                actor.last_speed = step.forward_speed;
                // A wall / barrier / other car stops the hull under throttle:
                // route it through `apply_solid_impact` so dents, hull damage
                // and the 4 s engine fire all behave like a prop-smash hit.
                let speed_after = step.forward_speed.abs();
                if driven
                    && !actor.destroyed
                    && input.throttle.abs() > 0.15
                    && speed_before > prop_impact::SOLID_IMPACT_SPEED
                    && speed_after < speed_before * 0.5
                    && let Some(kin) = world.body_kinematics(body)
                {
                    let travel_sign = if signed_speed_before >= 0.0 {
                        1.0
                    } else {
                        -1.0
                    };
                    let impact_dir = kin.forward() * travel_sign;
                    let impact = SolidImpact {
                        point: kin.pos + impact_dir * rig.collision_half.z,
                        normal: -impact_dir,
                        relative_speed: speed_before,
                        damage: hull_damage(speed_before),
                    };
                    let started_fire = actor.apply_solid_impact(&kin, &impact);
                    events.push(VehicleEvent::Dent {
                        id,
                        kind: actor.kind,
                        position: impact.point,
                        severity: (impact.damage / 200.0).clamp(0.05, 1.0),
                        damage: impact.damage,
                    });
                    if started_fire {
                        events.push(VehicleEvent::EngineFire {
                            id,
                            kind: actor.kind,
                            position: kin.pos,
                            seconds: ENGINE_FIRE_SECS,
                        });
                    }
                }
                actor.horn_secs = (actor.horn_secs - dt).max(0.0);
                actor.door_lock_secs = (actor.door_lock_secs - dt).max(0.0);
                let just_started_fire =
                    actor.destroyed && !actor.fire_reported && actor.fire_secs > 0.0;
                if let Some((radius, damage)) = actor.tick_damage(dt) {
                    if let Some(kin) = world.body_kinematics(body) {
                        events.push(VehicleEvent::Exploded {
                            id,
                            kind: actor.kind,
                            position: kin.pos,
                            radius,
                            damage,
                        });
                    }
                }
                if just_started_fire {
                    actor.fire_reported = true;
                    if let Some(kin) = world.body_kinematics(body) {
                        events.push(VehicleEvent::EngineFire {
                            id,
                            kind: actor.kind,
                            position: kin.pos,
                            seconds: ENGINE_FIRE_SECS,
                        });
                    }
                }
            }
            self.events.extend(events);
        }
    }

    /// Small-arms segment test against every live hull. Returns the nearest
    /// `(vehicle id, impact point)` and applies `damage` to that hull.
    pub fn bullet_hit(
        &mut self,
        world: &HybridPhysicsWorld,
        from: Vec3,
        to: Vec3,
        damage: f32,
    ) -> Option<(u32, Vec3)> {
        let mut best: Option<(f32, u32, Vec3)> = None;
        for actor in &self.actors {
            if actor.destroyed {
                continue;
            }
            let Some(kin) = actor.body_kinematics(world) else {
                continue;
            };
            let Some((t, point)) =
                segment_hits_box(from, to, kin.pos, kin.rot, actor.rig.collision_half)
            else {
                continue;
            };
            if best.is_none_or(|(best_t, _, _)| t < best_t) {
                best = Some((t, actor.id, point));
            }
        }
        let (_, id, point) = best?;
        self.actor_mut(id)?.apply_damage(damage);
        Some((id, point))
    }

    /// Radial explosion damage with linear falloff. Returns the hulls hit.
    pub fn apply_blast(
        &mut self,
        world: &HybridPhysicsWorld,
        center: Vec3,
        radius: f32,
        max_damage: f32,
    ) -> Vec<(u32, Vec3)> {
        let mut hits = Vec::new();
        for index in 0..self.actors.len() {
            let Some(kin) = self.actors[index].body_kinematics(world) else {
                continue;
            };
            let distance = kin.pos.distance(center);
            if distance > radius {
                continue;
            }
            let damage = max_damage * (1.0 - distance / radius).clamp(0.0, 1.0);
            if damage <= 0.0 {
                continue;
            }
            let id = self.actors[index].id;
            self.actors[index].apply_damage(damage);
            hits.push((id, kin.pos));
        }
        hits
    }

    /// Sweeps the driven vehicle's hull through the street props, applying the
    /// capped speed loss and hull damage for unbreakable props.
    pub fn sweep_street_props(
        &mut self,
        world: &mut HybridPhysicsWorld,
        props: &mut [BreakableStreetProp],
    ) -> PropSweepResult {
        let Some(id) = self.driven else {
            return PropSweepResult::default();
        };
        let Some(actor) = self.actor(id) else {
            return PropSweepResult::default();
        };
        let (body, kind, mass_kg, half) = (
            actor.body,
            actor.kind,
            actor.spec.mass_kg,
            actor.rig.collision_half,
        );
        let Some(kin) = world.body_kinematics(body) else {
            return PropSweepResult::default();
        };
        let motion = VehicleMotion {
            pos: kin.pos,
            yaw: kin.rot.to_euler(glam::EulerRot::YXZ).0,
            half,
            velocity: kin.linvel,
        };
        let result = sweep_props(&motion, mass_kg, props);
        if result.delta_v.length_squared() > 0.0 {
            world.apply_body_impulse(body, result.delta_v * mass_kg);
        }
        let mut events: Vec<VehicleEvent> = result
            .smashed
            .iter()
            .map(|smash| VehicleEvent::SmashedProp(*smash))
            .collect();
        if let Some(solid) = result.solid {
            let actor = self.actor_mut(id).expect("actor exists");
            let started_fire = actor.apply_solid_impact(&kin, &solid);
            events.push(VehicleEvent::Dent {
                id,
                kind,
                position: solid.point,
                severity: (solid.damage / 200.0).clamp(0.05, 1.0),
                damage: solid.damage,
            });
            if started_fire {
                events.push(VehicleEvent::EngineFire {
                    id,
                    kind,
                    position: kin.pos,
                    seconds: ENGINE_FIRE_SECS,
                });
            }
        }
        self.events.extend(events);
        result
    }

    /// Vehicle-vs-bot hit; adds wanted heat and reports a ragdoll impulse.
    pub fn hit_npc(
        &mut self,
        id: u32,
        relative_speed: f32,
        npc_mass_kg: f32,
        direction: Vec3,
    ) -> Option<NpcImpact> {
        let actor = self.actor(id)?;
        let impact = npc_impact(relative_speed, actor.spec.mass_kg, npc_mass_kg, direction)?;
        let kind = actor.kind;
        self.events.push(VehicleEvent::HitNpc { id, kind, impact });
        Some(impact)
    }

    // -----------------------------------------------------------------------
    // Traffic occupancy hand-off (W2)
    // -----------------------------------------------------------------------

    /// Publishes every live hull to the traffic authority. Call once per fixed
    /// tick, before [`AmbientTrafficPool::update`], so ambient cars stop behind
    /// physical bodies instead of sharing their lane slot.
    pub fn publish_traffic(
        &self,
        world: &HybridPhysicsWorld,
        net: &LaneNetwork,
        pool: &mut AmbientTrafficPool,
    ) -> usize {
        let bodies: Vec<PhysicalTrafficBody> = self
            .actors
            .iter()
            .filter_map(|actor| {
                let kin = world.body_kinematics(actor.body)?;
                let ground =
                    Vec3::new(kin.pos.x, kin.pos.y - actor.rig.collision_half.y, kin.pos.z);
                let lane = net
                    .project(ground, TRAFFIC_LANE_PROBE_M)
                    .map(|(lane, along, _)| (lane, along));
                Some(actor.traffic_body(&kin, lane))
            })
            .collect();
        pool.publish_physical(bodies)
    }

    /// Atomic ambient → physical promotion.
    ///
    /// The pool drops its kinematic actor in the same call that reserves the
    /// slot, so no tick can simulate both bodies. The new body spawns at the
    /// ticket pose and keeps the reserved vehicle id.
    pub fn adopt_ambient(
        &mut self,
        world: &mut HybridPhysicsWorld,
        net: &LaneNetwork,
        pool: &mut AmbientTrafficPool,
        ambient_id: u64,
        rig: VehicleRig,
    ) -> Option<u32> {
        let archetype = pool.ambient_archetype(ambient_id)?;
        let kind = VehicleKind::from_asset(archetype.asset())?;
        let vehicle_id = self.next_id;
        let ticket = pool.promote_to_physical(net, ambient_id, vehicle_id)?;
        // The proxy box and the new hull are the same volume, and both swaps
        // happen here: no tick can ever see the car twice or not at all.
        self.release_ambient_proxy(world, ambient_id);
        let id = self.spawn(
            world,
            kind,
            rig,
            ticket.position,
            ticket.yaw,
            Occupant::Civilian,
        );
        if id != vehicle_id {
            pool.release_physical(vehicle_id);
            return None;
        }
        Some(id)
    }

    /// Releases lane-slot ownership for a hull that leaves the world.
    pub fn release_traffic(&mut self, pool: &mut AmbientTrafficPool, vehicle_id: u32) -> bool {
        pool.release_physical(vehicle_id)
    }

    /// Bounded low-speed separation against ambient hulls that could not yield
    /// (the player pushing into the tail of a stopped queue). Returns how many
    /// physical hulls were adjusted.
    pub fn resolve_traffic_contacts(
        &mut self,
        world: &mut HybridPhysicsWorld,
        pool: &AmbientTrafficPool,
    ) -> usize {
        let occupancy = pool.occupancy();
        let ambient: Vec<SweptEnvelope> = occupancy
            .envelopes()
            .iter()
            .copied()
            .filter(|envelope| envelope.actor.kind == TrafficActorKind::Ambient)
            .collect();
        if ambient.is_empty() {
            return 0;
        }
        let mut adjusted = 0;
        for actor in &self.actors {
            if actor.destroyed {
                continue;
            }
            let Some(kin) = world.body_kinematics(actor.body) else {
                continue;
            };
            let own = actor.hull_box(&kin);
            for envelope in &ambient {
                let other = physics::HullBox::new(
                    envelope.center(),
                    Vec3::new(
                        0.5 * (envelope.max_x - envelope.min_x),
                        0.5 * (envelope.top_y - envelope.bottom_y),
                        0.5 * (envelope.max_z - envelope.min_z),
                    ),
                );
                if physics::resolve_low_speed_contact(world, actor.body, own, other).is_some() {
                    adjusted += 1;
                    break;
                }
            }
        }
        adjusted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_physics::{ColliderKind, ColliderTag};
    use glam::Quat;

    const DT: f32 = 1.0 / 128.0;

    fn flat_world() -> HybridPhysicsWorld {
        let mut world = HybridPhysicsWorld::new(DT);
        world.add_static_box(
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(400.0, 0.5, 400.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: engine_core::MaterialKind::Concrete,
            },
        );
        world
    }

    fn setup(kind: VehicleKind) -> (HybridPhysicsWorld, VehicleManager, u32) {
        let rig = load_vehicle_rig(kind).unwrap_or_else(|| panic!("{kind:?} rig"));
        let mut world = flat_world();
        let mut manager = VehicleManager::new();
        let id = manager.spawn(&mut world, kind, rig, Vec3::ZERO, 0.0, Occupant::Empty);
        (world, manager, id)
    }

    fn tick(world: &mut HybridPhysicsWorld, manager: &mut VehicleManager, input: VehicleInput) {
        manager.step(world, DT, input);
        world.step();
    }

    #[test]
    fn ambient_promotion_is_atomic_and_publishes_one_body() {
        use crate::metamap::schema::central_v022_fixture;
        use crate::metamap::traffic_ai::{
            AmbientArchetype, AmbientTrafficPool, LaneNetwork, LaneSlot, TrafficQuality,
        };

        let net = LaneNetwork::from_metamap(central_v022_fixture());
        let lane = net
            .lanes()
            .iter()
            .find(|lane| !lane.is_tram_track && lane.length_m > 24.0)
            .map(|lane| lane.id)
            .expect("the fixture has a road lane");
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 4);
        let ambient = pool.insert_ambient(lane, 6.0, AmbientArchetype::Taxi);
        let mut world = flat_world();
        let mut manager = VehicleManager::new();
        let rig = load_vehicle_rig(VehicleKind::HkTaxi).expect("taxi rig");
        let id = manager
            .adopt_ambient(&mut world, &net, &mut pool, ambient, rig)
            .expect("promotion ticket");

        // One authority only: the kinematic actor is gone, the body exists.
        assert_eq!(manager.actors.len(), 1);
        assert!(manager.actor(id).is_some());
        assert!(pool.vehicles().iter().all(|car| car.id != ambient));
        assert_eq!(pool.promoted_total(), 1);
        let slot = LaneSlot::containing(lane, 6.0);
        assert_eq!(pool.lane_slot_owner(slot), Some(id));
        assert!(
            pool.promote_to_physical(&net, ambient, 99).is_none(),
            "an ambient actor can only be promoted once"
        );

        // The registry republishes the hull every tick; ownership is unchanged.
        assert!(manager.publish_traffic(&world, &net, &mut pool) > 0);
        assert_eq!(pool.physical().len(), 1);
        assert_eq!(pool.physical()[0].vehicle_id, id);
        assert_eq!(pool.lane_slot_owner(slot), Some(id));

        // Despawning releases the slot for ambient traffic again.
        assert!(manager.release_traffic(&mut pool, id));
        assert_eq!(pool.lane_slot_owner(slot), None);
        assert!(pool.physical().is_empty());
    }

    fn body_bounds(graph: &VehicleGraph) -> (Vec3, Vec3) {
        let body = graph.part_for(0, "body").expect("body part");
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for point in &body.positions {
            // Parts store node-local geometry; `rest` brings them to model space.
            let p = body.rest.transform_point3(Vec3::from(*point));
            min = min.min(p);
            max = max.max(p);
        }
        (min, max)
    }

    #[test]
    fn authored_wheel_mounts_keep_static_contact_on_the_ground() {
        for kind in VehicleKind::ALL {
            let graph = load_vehicle_graph(kind).unwrap_or_else(|| panic!("{kind:?} GLB"));
            let rig = VehicleRig::from_graph(&graph).expect("rig");
            let expected_wheels = if kind == VehicleKind::Caiman { 6 } else { 4 };
            assert_eq!(
                rig.wheel_count() as usize,
                expected_wheels,
                "{kind:?}: wheel count"
            );
            assert_eq!(
                rig.wheels_active_count(),
                expected_wheels,
                "{kind:?}: active wheel count"
            );
            for wheel in &graph.wheels {
                let index = wheel.corner.index();
                let authored = rig.collision_center + rig.mounts[index];
                assert!(
                    (authored - wheel.hub).length() < 1e-4,
                    "{kind:?}: {} hub must stay at the authored mount",
                    wheel.corner.name()
                );
                assert!(
                    (wheel.hub.y - wheel.radius).abs() < 0.02,
                    "{kind:?}: {} static contact {} != radius {}",
                    wheel.corner.name(),
                    wheel.hub.y,
                    wheel.radius
                );
            }
            assert!(
                (rig.static_hub_height() - rig.wheel_radius).abs() < 0.02,
                "{kind:?}: hub height {} vs radius {}",
                rig.static_hub_height(),
                rig.wheel_radius
            );
        }
    }

    #[test]
    fn static_vehicles_settle_on_y_zero_without_suspension_travel() {
        for kind in VehicleKind::ALL {
            let (mut world, mut manager, id) = setup(kind);
            for _ in 0..128 {
                tick(&mut world, &mut manager, VehicleInput::NEUTRAL);
            }
            let actor = manager.actor(id).expect("actor");
            let kin = world.body_kinematics(actor.body).expect("kinematics");
            let ride_height = actor.rig.collision_half.y;
            assert!(
                (kin.pos.y - ride_height).abs() < 0.04,
                "{kind:?}: ride height {} vs authored {}",
                kin.pos.y,
                ride_height
            );
            for corner in WheelCorner::ALL {
                let index = corner.index();
                if !actor.rig.active[index] {
                    continue;
                }
                assert!(
                    actor.wheels.contact[index],
                    "{kind:?}: {} lost ground at rest",
                    corner.name()
                );
                assert!(
                    actor.wheels.travel[index].abs() < 0.035,
                    "{kind:?}: {} travel {} at rest",
                    corner.name(),
                    actor.wheels.travel[index]
                );
                let hub = kin.pos
                    + kin.rot * actor.rig.mounts[index]
                    + kin.up() * actor.wheels.travel[index];
                let bottom = hub.y - actor.rig.wheel_radius;
                assert!(
                    bottom.abs() < 0.04,
                    "{kind:?}: {} tyre contact y={bottom}",
                    corner.name()
                );
            }
        }
    }

    #[test]
    fn full_bump_and_full_rebound_clamp_without_dislodging_the_wheels() {
        for kind in VehicleKind::ALL {
            let (mut world, mut manager, id) = setup(kind);
            for _ in 0..64 {
                tick(&mut world, &mut manager, VehicleInput::NEUTRAL);
            }
            let actor = manager.actor(id).expect("actor");
            let half = actor.rig.collision_half;
            let spec = actor.spec;
            let body = actor.body;

            // Full bump: the chassis sinks until the tyres reach the bump stop.
            world.reset_body_pose(
                body,
                Vec3::new(0.0, half.y - spec.max_bump - 0.01, 0.0),
                Quat::IDENTITY,
            );
            tick(&mut world, &mut manager, VehicleInput::NEUTRAL);
            {
                let actor = manager.actor(id).expect("actor");
                let kin = world.body_kinematics(actor.body).expect("kinematics");
                for corner in WheelCorner::ALL {
                    let index = corner.index();
                    if !actor.rig.active[index] {
                        continue;
                    }
                    assert!(
                        (actor.wheels.compression[index] - spec.max_bump).abs() < 1e-3,
                        "{kind:?}: {} bump clamp {} vs {}",
                        corner.name(),
                        actor.wheels.compression[index],
                        spec.max_bump
                    );
                    let local = kin.rot.inverse()
                        * ((kin.pos
                            + kin.rot * actor.rig.mounts[index]
                            + kin.up() * actor.wheels.travel[index])
                            - kin.pos);
                    let offset = local - actor.rig.mounts[index];
                    assert!(
                        offset.x.abs() < 1e-4 && offset.z.abs() < 1e-4,
                        "{kind:?}: {} left its mount during bump: {offset:?}",
                        corner.name()
                    );
                    assert!(
                        (offset.y - spec.max_bump).abs() < 1e-3,
                        "{kind:?}: {} bump travel {}",
                        corner.name(),
                        offset.y
                    );
                }
                assert!(
                    kin.up().dot(Vec3::Y) > 0.95,
                    "{kind:?}: suspension inverted"
                );
            }

            // Full rebound: lift the chassis until the droop clamp stops the wheel.
            world.reset_body_pose(
                body,
                Vec3::new(0.0, half.y + spec.max_droop + 0.02, 0.0),
                Quat::IDENTITY,
            );
            tick(&mut world, &mut manager, VehicleInput::NEUTRAL);
            {
                let actor = manager.actor(id).expect("actor");
                let kin = world.body_kinematics(actor.body).expect("kinematics");
                for corner in WheelCorner::ALL {
                    let index = corner.index();
                    if !actor.rig.active[index] {
                        continue;
                    }
                    assert!(
                        (actor.wheels.compression[index] + spec.max_droop).abs() < 1e-3,
                        "{kind:?}: {} droop clamp {} vs -{}",
                        corner.name(),
                        actor.wheels.compression[index],
                        spec.max_droop
                    );
                    let local = kin.rot.inverse()
                        * ((kin.pos
                            + kin.rot * actor.rig.mounts[index]
                            + kin.up() * actor.wheels.travel[index])
                            - kin.pos);
                    let offset = local - actor.rig.mounts[index];
                    assert!(
                        offset.x.abs() < 1e-4 && offset.z.abs() < 1e-4,
                        "{kind:?}: {} left its mount during rebound: {offset:?}",
                        corner.name()
                    );
                    assert!(
                        (offset.y + spec.max_droop).abs() < 1e-3,
                        "{kind:?}: {} rebound travel {}",
                        corner.name(),
                        offset.y
                    );
                }
                assert!(
                    kin.up().dot(Vec3::Y) > 0.95,
                    "{kind:?}: rebound inverted the suspension"
                );
            }
        }
    }

    #[test]
    fn high_speed_turn_never_separates_the_wheels() {
        for kind in [
            VehicleKind::PatrolCar,
            VehicleKind::Bearcat,
            VehicleKind::Caiman,
            VehicleKind::CyberCoupe,
        ] {
            let (mut world, mut manager, id) = setup(kind);
            manager.driven = Some(id);
            manager.actors[0].occupant = Occupant::Player;
            for _ in 0..32 {
                tick(&mut world, &mut manager, VehicleInput::NEUTRAL);
            }
            // Build speed on the straight.
            let throttle = VehicleInput {
                throttle: 1.0,
                ..VehicleInput::NEUTRAL
            };
            for _ in 0..640 {
                tick(&mut world, &mut manager, throttle);
            }
            // Hard left at speed with a touch of throttle.
            let turn = VehicleInput {
                throttle: 0.6,
                steer: 1.0,
                ..VehicleInput::NEUTRAL
            };
            let mut max_speed: f32 = 0.0;
            for _ in 0..384 {
                tick(&mut world, &mut manager, turn);
                let actor = manager.actor(id).expect("actor");
                let kin = world.body_kinematics(actor.body).expect("kinematics");
                max_speed = max_speed.max(kin.linvel.length());
                assert!(
                    kin.pos.is_finite() && kin.rot.is_finite(),
                    "{kind:?}: non-finite chassis pose"
                );
                assert!(kin.pos.y > 0.10, "{kind:?}: chassis sank to {}", kin.pos.y);
                assert!(
                    kin.up().dot(Vec3::Y) > 0.45,
                    "{kind:?}: vehicle flipped in the turn (up.y {})",
                    kin.up().dot(Vec3::Y)
                );
                for corner in WheelCorner::ALL {
                    let index = corner.index();
                    if !actor.rig.active[index] {
                        continue;
                    }
                    let travel = actor.wheels.travel[index];
                    assert!(
                        travel.is_finite()
                            && travel >= -actor.spec.max_droop - 1e-4
                            && travel <= actor.spec.max_bump + 1e-4,
                        "{kind:?}: {} travel {travel} outside clamp",
                        corner.name()
                    );
                    let visual = kin.pos + kin.rot * actor.rig.mounts[index] + kin.up() * travel;
                    let local = kin.rot.inverse() * (visual - kin.pos);
                    let offset = local - actor.rig.mounts[index];
                    assert!(
                        offset.x.abs() < 1e-4 && offset.z.abs() < 1e-4,
                        "{kind:?}: {} separated laterally at speed: {offset:?}",
                        corner.name()
                    );
                }
            }
            assert!(
                max_speed > 8.0,
                "{kind:?}: never reached speed ({max_speed:.2} m/s)"
            );
            let actor = manager.actor(id).expect("actor");
            let grounded = WheelCorner::ALL
                .iter()
                .filter(|corner| actor.wheels.contact[corner.index()])
                .count();
            assert!(grounded >= 2, "{kind:?}: only {grounded} wheels grounded");
        }
    }

    /// v0.2.2 shipped with the SWAT/Bearcat/Caiman tyres hanging outside their
    /// arches. Keep those documents as a regression: every tyre must stay inside
    /// the body silhouette with its contact patch on y = 0.
    #[test]
    fn legacy_swat_bearcat_caiman_dislodged_tyre_regression() {
        for kind in [
            VehicleKind::PatrolCar,
            VehicleKind::Bearcat,
            VehicleKind::Caiman,
        ] {
            let graph = load_vehicle_graph(kind).expect("GLB");
            let rig = VehicleRig::from_graph(&graph).expect("rig");
            let (body_min, body_max) = body_bounds(&graph);
            let body_abs_x = body_min.x.abs().max(body_max.x.abs());
            for corner in WheelCorner::ALL {
                let index = corner.index();
                if !rig.active[index] {
                    continue;
                }
                let spin_name = format!("{}_spin", corner.name());
                let spin = graph
                    .part_for(0, &spin_name)
                    .unwrap_or_else(|| panic!("{kind:?}: missing {spin_name}"));
                let mut wheel_min = Vec3::splat(f32::MAX);
                let mut wheel_max = Vec3::splat(f32::MIN);
                for point in &spin.positions {
                    let p = spin.rest.transform_point3(Vec3::from(*point));
                    wheel_min = wheel_min.min(p);
                    wheel_max = wheel_max.max(p);
                }
                let wheel_abs_x = wheel_min.x.abs().max(wheel_max.x.abs());
                assert!(
                    wheel_abs_x <= body_abs_x + 0.02,
                    "{kind:?}: {} tyre x={wheel_abs_x} outside body {body_abs_x}",
                    corner.name()
                );
                assert!(
                    wheel_min.y.abs() < 0.01,
                    "{kind:?}: {} contact y={}",
                    corner.name(),
                    wheel_min.y
                );
                assert!(
                    wheel_max.z <= body_max.z + 0.02 && wheel_min.z >= body_min.z - 0.02,
                    "{kind:?}: {} outside the body length",
                    corner.name()
                );
                assert!(
                    wheel_max.y <= body_max.y + 0.02,
                    "{kind:?}: {} above the roof",
                    corner.name()
                );
            }
        }
    }

    #[test]
    fn drive_prompt_enter_and_exit_use_the_authored_hull() {
        let (world, mut manager, id) = setup(VehicleKind::HkTaxi);
        let actor = manager.actor(id).expect("actor");
        let kin = world.body_kinematics(actor.body).expect("kinematics");
        let door = actor.driver_door(&kin);
        let player = door + Vec3::new(0.2, 0.0, 0.0);
        let prompt = manager.drive_prompt(&world, player).expect("door prompt");
        assert_eq!(prompt.vehicle_id, id);
        assert!(prompt.prompt.contains("HK TAXI"), "{}", prompt.prompt);
        assert_eq!(manager.enter_nearest(&world, player), Some(id));
        assert_eq!(manager.driven, Some(id));
        assert_eq!(manager.actor(id).unwrap().occupant, Occupant::Player);

        let exit = manager.exit_driven(&world, player).expect("exit");
        assert!(!exit.tumble);
        assert_eq!(exit.scrape_damage, 0.0);
        let kin = world
            .body_kinematics(manager.actor(id).unwrap().body)
            .unwrap();
        let side = (exit.position - kin.pos).dot(kin.right()).abs();
        assert!(
            side > manager.actor(id).unwrap().rig.collision_half.x + 0.5,
            "exit spot {side} is inside the hull"
        );
        assert!(
            manager.drive_prompt(&world, exit.position).is_none(),
            "door lock must block an instant re-entry"
        );
    }

    #[test]
    fn drive_prompt_accepts_both_flanks_and_rejects_a_distant_player() {
        let (world, mut manager, id) = setup(VehicleKind::HkTaxi);
        let actor = manager.actor(id).expect("actor");
        let kin = world.body_kinematics(actor.body).expect("kinematics");
        let half = actor.rig.collision_half;
        for side in [-1.0f32, 1.0] {
            let beside = kin.pos + kin.right() * side * (half.x + 0.9);
            let player = Vec3::new(beside.x, 0.0, beside.z);
            assert!(
                manager.drive_prompt(&world, player).is_some(),
                "{side:+.0} side must offer the prompt"
            );
        }
        // 4 m off the flank is outside the 3.4 m hull range.
        let far = kin.pos + kin.right() * (half.x + 4.0);
        assert!(
            manager
                .drive_prompt(&world, Vec3::new(far.x, 0.0, far.z))
                .is_none(),
            "4 m away must not offer the prompt"
        );
        // Entering works from the passenger side, which the old door-point
        // distance rejected.
        let passenger = kin.pos - kin.right() * (half.x + 0.9);
        assert_eq!(
            manager.enter_nearest(&world, Vec3::new(passenger.x, 0.0, passenger.z)),
            Some(id)
        );
        assert_eq!(manager.driven, Some(id));
    }

    #[test]
    fn glb_draw_sits_every_tyre_on_the_contact_patch() {
        for kind in VehicleKind::ALL {
            let graph = load_vehicle_graph(kind).unwrap_or_else(|| panic!("{kind:?} GLB"));
            let rig = VehicleRig::from_graph(&graph).expect("rig");
            // The draw lowers the collider centre to the GLB contact-patch
            // origin: ride height minus the model-space collider centre.
            let base_y = rig.collision_half.y - rig.collision_center.y;
            for corner in WheelCorner::ALL {
                if !rig.active[corner.index()] {
                    continue;
                }
                let mut lowest = f32::MAX;
                for part in graph.parts.iter().filter(|p| p.lod == 0) {
                    if part.wheel != Some(corner) {
                        continue;
                    }
                    for point in &part.positions {
                        let model = part.rest.transform_point3(Vec3::from(*point));
                        lowest = lowest.min(model.y);
                    }
                }
                assert!(lowest < f32::MAX, "{kind:?}: no mesh for {}", corner.name());
                let bottom = base_y + lowest;
                assert!(
                    bottom.abs() < 0.05,
                    "{kind:?}: {} tyre bottom {bottom} m off the ground",
                    corner.name()
                );
            }
        }
    }

    /// Roadmap §7 driving gate: top speed, a handbrake turn, and a bollard that
    /// costs the hull only a little speed.
    #[test]
    fn section7_taxi_drives_turns_and_shrugs_off_a_bollard() {
        fn driven_taxi() -> (HybridPhysicsWorld, VehicleManager, u32) {
            let (world, mut manager, id) = setup(VehicleKind::HkTaxi);
            manager.actor_mut(id).expect("actor").occupant = Occupant::Player;
            manager.driven = Some(id);
            (world, manager, id)
        }
        fn speed(world: &HybridPhysicsWorld, manager: &VehicleManager, id: u32) -> f32 {
            world
                .body_kinematics(manager.actor(id).expect("actor").body)
                .expect("kinematics")
                .linvel
                .length()
        }

        // (a) straight line: the taxi must clear 20 m/s on the flat pad.
        {
            let (mut world, mut manager, id) = driven_taxi();
            let go = VehicleInput {
                throttle: 1.0,
                ..VehicleInput::NEUTRAL
            };
            let mut top = 0.0f32;
            for _ in 0..900 {
                tick(&mut world, &mut manager, go);
                top = top.max(speed(&world, &manager, id));
            }
            assert!(top > 20.0, "taxi topped out at {top:.1} m/s");
        }

        // (b) Des Voeux -> Pedder style 90 degree handbrake turn.
        {
            let (mut world, mut manager, id) = driven_taxi();
            let go = VehicleInput {
                throttle: 1.0,
                ..VehicleInput::NEUTRAL
            };
            for _ in 0..420 {
                tick(&mut world, &mut manager, go);
            }
            let yaw = |world: &HybridPhysicsWorld, manager: &VehicleManager| {
                world
                    .body_kinematics(manager.actor(id).expect("actor").body)
                    .expect("kinematics")
                    .rot
                    .to_euler(glam::EulerRot::YXZ)
                    .0
            };
            let entry_speed = speed(&world, &manager, id);
            assert!(entry_speed > 12.0, "turn entry speed {entry_speed:.1} m/s");
            let yaw0 = yaw(&world, &manager);
            let pull = VehicleInput {
                throttle: 0.25,
                steer: 1.0,
                brake: false,
                handbrake: true,
            };
            for _ in 0..150 {
                tick(&mut world, &mut manager, pull);
            }
            let delta = (yaw(&world, &manager) - yaw0).rem_euclid(std::f32::consts::TAU);
            let turned = delta.min(std::f32::consts::TAU - delta).to_degrees();
            assert!(
                (60.0..=150.0).contains(&turned),
                "handbrake pulled {turned:.0} deg through the corner"
            );
        }

        // (c) bollard strike: a 5.5 kN.s post may cost at most 15% of the speed.
        {
            let (mut world, mut manager, id) = driven_taxi();
            let go = VehicleInput {
                throttle: 1.0,
                ..VehicleInput::NEUTRAL
            };
            for _ in 0..420 {
                tick(&mut world, &mut manager, go);
            }
            let kin = world
                .body_kinematics(manager.actor(id).expect("actor").body)
                .expect("kinematics");
            let heading = kin.linvel.normalize_or_zero();
            assert!(heading.length() > 0.5, "the taxi is not rolling");
            let mut props = [BreakableStreetProp::new(
                1,
                StreetPropKind::Bollard,
                kin.pos + heading * 7.0,
                Vec3::new(0.15, 0.55, 0.15),
            )];
            let mut before = 0.0f32;
            let mut after = 0.0f32;
            for _ in 0..60 {
                let prev = speed(&world, &manager, id);
                tick(&mut world, &mut manager, go);
                let sweep = manager.sweep_street_props(&mut world, &mut props);
                // A bollard is above the smash threshold at speed, so it breaks;
                // accept the solid path too in case the momentum check changes.
                if !props[0].intact || sweep.solid.is_some() {
                    before = prev;
                    after = speed(&world, &manager, id);
                    break;
                }
            }
            assert!(after > 0.0, "the taxi never reached the bollard");
            let loss = 1.0 - after / before;
            assert!(
                loss < 0.15,
                "bollard cost {:.1}% of the speed ({before:.1} -> {after:.1} m/s)",
                loss * 100.0
            );
        }
    }

    #[test]
    fn carjacking_a_civilian_reports_wanted_heat() {
        let mut world = flat_world();
        let mut manager = VehicleManager::new();
        let rig = load_vehicle_rig(VehicleKind::HkTaxi).expect("rig");
        let id = manager.spawn(
            &mut world,
            VehicleKind::HkTaxi,
            rig,
            Vec3::new(12.0, 0.0, 0.0),
            0.0,
            Occupant::Civilian,
        );
        manager.take_events();
        let actor = manager.actor(id).expect("actor");
        let kin = world.body_kinematics(actor.body).expect("kinematics");
        let door = actor.driver_door(&kin);
        assert_eq!(manager.enter_nearest(&world, door), Some(id));
        let events = manager.take_events();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, VehicleEvent::CivilianEjected { wanted_heat: 1, .. })),
            "missing civilian ejection: {events:?}"
        );
    }

    #[test]
    fn jumping_out_at_speed_tumbles_for_scrape_damage() {
        let (mut world, mut manager, id) = setup(VehicleKind::CyberCoupe);
        let actor = manager.actor(id).expect("actor");
        let kin = world.body_kinematics(actor.body).expect("kinematics");
        let door = actor.driver_door(&kin);
        let body = actor.body;
        manager.enter_nearest(&world, door).expect("enter");
        world.set_body_velocities(body, Vec3::new(0.0, 0.0, -18.0), Vec3::ZERO);
        let exit = manager.exit_driven(&world, door).expect("exit");
        assert!(exit.tumble);
        assert_eq!(exit.scrape_damage, EXIT_SCRAPE_DAMAGE);
        assert_eq!(manager.driven, None);
        assert_eq!(manager.actor(id).unwrap().occupant, Occupant::Empty);
    }

    #[test]
    fn destroyed_hulls_burn_for_four_seconds_then_explode() {
        let (mut world, mut manager, id) = setup(VehicleKind::HkTaxi);
        let actor = manager.actor_mut(id).expect("actor");
        let max_hp = actor.max_hp();
        assert!(!actor.apply_damage(max_hp - 1.0));
        assert!(actor.apply_damage(10.0));
        assert!(actor.destroyed);
        manager.take_events();
        let mut exploded = false;
        for _ in 0..((ENGINE_FIRE_SECS * 128.0) as usize + 4) {
            tick(&mut world, &mut manager, VehicleInput::NEUTRAL);
            for event in manager.take_events() {
                if let VehicleEvent::Exploded { radius, damage, .. } = event {
                    assert!((radius - 5.5).abs() < 1e-3);
                    assert!((damage - 140.0).abs() < 1e-3);
                    exploded = true;
                }
            }
        }
        assert!(exploded, "vehicle never exploded");
        assert!(manager.actor(id).unwrap().exploded);
    }

    #[test]
    fn shooting_patrol_car_raycast_damages_hull_and_spawns_debris() {
        let (mut world, mut manager, id) = setup(VehicleKind::PatrolCar);
        world.step();
        let kin = world
            .body_kinematics(manager.actor(id).expect("actor").body)
            .expect("kinematics");
        let hit = engine_physics::cast_ray(
            &world,
            kin.pos + Vec3::new(0.0, 0.0, -8.0),
            Vec3::Z,
            16.0,
            true,
        )
        .expect("bullet ray hits patrol car collider");
        assert_eq!(hit.tag.kind, ColliderKind::Vehicle);
        assert_eq!(hit.tag.id, id);

        let mut destruction = engine_physics::DestructionSystem::new();
        let actor = manager.actor_mut(hit.tag.id).expect("actor by tag");
        let max_hp = actor.max_hp();
        actor.apply_damage(34.0);
        assert!(actor.hp < max_hp);
        let body = actor.body;
        world.apply_body_impulse(body, Vec3::new(0.0, 180.0, 476.0));
        destruction.spawn_vehicle_hit_debris(&mut world, hit.pos, hit.normal, 34.0);
        assert!(!destruction.debris.is_empty());
    }

    #[test]
    fn solid_impacts_add_dents_and_strip_hp() {
        let (world, mut manager, id) = setup(VehicleKind::PatrolCar);
        let actor = manager.actor_mut(id).expect("actor");
        let kin = world.body_kinematics(actor.body).expect("kinematics");
        let hp = actor.hp;
        let impact = SolidImpact {
            point: kin.pos + kin.forward() * 2.0,
            normal: -kin.forward(),
            relative_speed: 12.0,
            damage: 20.0,
        };
        assert!(!actor.apply_solid_impact(&kin, &impact));
        assert!((actor.hp - (hp - 20.0)).abs() < 1e-3);
        assert_eq!(actor.dents.len(), 1);
        for _ in 0..MAX_DENTS + 3 {
            let _ = actor.apply_solid_impact(&kin, &impact);
        }
        assert_eq!(actor.dents.len(), MAX_DENTS);
    }

    #[test]
    fn civilian_vehicle_glbs_are_committed_within_budget() {
        let manifest_path = vehicles_asset_dir().join("vehicles_manifest.json");
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).expect("manifest"))
                .expect("manifest json");
        let entries = manifest["vehicles"].as_array().expect("vehicles array");
        for kind in VehicleKind::CIVILIAN {
            let path = vehicles_asset_dir()
                .join(kind.asset())
                .join(format!("{}.glb", kind.asset()));
            let bytes = std::fs::metadata(&path)
                .unwrap_or_else(|_| panic!("missing {}", path.display()))
                .len();
            assert!(
                bytes <= 2 * 1024 * 1024,
                "{kind:?}: GLB {bytes} bytes > 2 MB"
            );
            let graph = load_vehicle_graph(kind).expect("parse");
            assert_eq!(graph.wheels.len(), 4, "{kind:?}: four wheel pivots");
            assert!(graph.draw_calls(0) > 0 && graph.draw_calls(1) > 0);
            let lod0: usize = graph
                .parts
                .iter()
                .filter(|part| part.lod == 0)
                .map(|part| part.indices.len() / 3)
                .sum();
            let lod1: usize = graph
                .parts
                .iter()
                .filter(|part| part.lod == 1)
                .map(|part| part.indices.len() / 3)
                .sum();
            assert!(lod1 > 0 && lod1 < lod0, "{kind:?}: LOD1 {lod1} vs {lod0}");
            assert!(
                graph.collision_size().min_element() > 0.5,
                "{kind:?}: collision proxy"
            );
            let entry = entries
                .iter()
                .find(|entry| entry["name"] == kind.asset())
                .unwrap_or_else(|| panic!("{kind:?}: missing manifest entry"));
            assert_eq!(
                entry["glb_bytes"].as_u64().unwrap_or(0),
                bytes as u64,
                "{kind:?}: manifest glb_bytes"
            );
            assert!(
                entry["dimensions"]["length_m"].as_f64().unwrap_or(0.0) > 2.0,
                "{kind:?}: missing dimensions"
            );
        }
    }

    #[test]
    fn render_pose_carries_the_suspension_travel_per_corner() {
        let (_world, mut manager, id) = setup(VehicleKind::Caiman);
        manager.actor_mut(id).unwrap().wheels.travel[WheelCorner::RearLeft.index()] = 0.07;
        let actor = manager.actor(id).unwrap();
        let pose = actor.render_pose(0, 0.0);
        assert!((pose.travel[WheelCorner::RearLeft.index()] - 0.07).abs() < 1e-6);
        assert_eq!(pose.travel[WheelCorner::FrontRight.index()], 0.0);
        assert!(pose.lamps > 0.5);
    }

    // -----------------------------------------------------------------------
    // V: visible cars without a queryable hull
    // -----------------------------------------------------------------------

    use crate::metamap::schema::central_v022_fixture;
    use crate::metamap::traffic_ai::{
        AmbientArchetype, AmbientTrafficPool, LaneNetwork, TrafficQuality,
    };

    fn traffic(
        net_lane: u32,
        distance: f32,
        archetype: AmbientArchetype,
    ) -> (LaneNetwork, AmbientTrafficPool, u64) {
        let net = LaneNetwork::from_metamap(central_v022_fixture());
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Standard, 5);
        let id = pool.insert_ambient(net_lane, distance, archetype);
        (net, pool, id)
    }

    fn pool_pose(net: &LaneNetwork, pool: &AmbientTrafficPool, id: u64) -> (Vec3, f32) {
        let car = pool
            .vehicles()
            .iter()
            .find(|car| car.id == id)
            .expect("ambient");
        let pos = pool.vehicle_position(net, car).expect("lane sample");
        let yaw = net.lane(car.lane).map(|lane| lane.yaw()).unwrap_or(0.0);
        (pos, yaw)
    }

    /// Walks the real capsule into the car footprint from one car-local side
    /// and reports whether the feet ever entered it.
    fn walks_into_hull(
        world: &HybridPhysicsWorld,
        center: Vec3,
        yaw: f32,
        half: Vec3,
        side: Vec3,
        start_gap: f32,
    ) -> bool {
        let rot = Quat::from_rotation_y(yaw);
        let start = center + rot * (side * (half.x.max(half.z) + start_gap));
        let mut controller =
            engine_physics::CsPlayerController::new(Vec3::new(start.x, center.y - half.y, start.z));
        let wish = -rot * side;
        let mut entered = false;
        for _ in 0..384 {
            controller.step(
                world,
                engine_physics::CsMovementInput {
                    wish_dir: wish,
                    sprint: true,
                    ..Default::default()
                },
                DT,
            );
            let local =
                rot.inverse() * (controller.pos - Vec3::new(center.x, center.y - half.y, center.z));
            if local.x.abs() <= half.x && local.z.abs() <= half.z {
                entered = true;
            }
        }
        entered
    }

    fn contact_sides() -> [(&'static str, Vec3); 4] {
        [
            ("front", Vec3::NEG_Z),
            ("rear", Vec3::Z),
            ("left", Vec3::NEG_X),
            ("right", Vec3::X),
        ]
    }

    /// A visible ambient car is solid on foot, even though it has no physics
    /// hull: the proxy box the manager derives from the authored rig stands in.
    #[test]
    fn a_visible_ambient_car_is_solid_on_foot() {
        let (net, pool, ambient) = traffic(0, 12.0, AmbientArchetype::Taxi);
        let (pos, _) = pool_pose(&net, &pool, ambient);
        let mut world = flat_world();
        let mut manager = VehicleManager::new();
        assert_eq!(
            manager.sync_ambient_proxies(&mut world, &net, &pool, pos),
            1,
            "one visible car, one proxy"
        );
        let proxy = *manager.proxy_for_ambient(ambient).expect("proxy");
        assert_eq!(
            ColliderTag::unpack(
                world
                    .inner
                    .colliders
                    .get(proxy.collider)
                    .expect("collider")
                    .user_data
            )
            .kind,
            ColliderKind::Vehicle,
            "the capsule only resolves vehicle-tagged shapes"
        );
        for (side_name, side) in contact_sides() {
            let entered = walks_into_hull(&world, proxy.center, proxy.yaw, proxy.half, side, 5.0);
            assert!(
                !entered,
                "{side_name}: capsule walked through the visible taxi"
            );
        }
        assert_eq!(manager.actors.len(), 0, "a proxy is not a simulated car");
        assert_eq!(pool.vehicles().len(), 1, "the car still drives its lane");
    }

    /// The proxy follows the car and is released when the car streams out.
    #[test]
    fn a_proxy_follows_a_moving_car_and_releases_on_stream_out() {
        let (net, mut pool, ambient) = traffic(0, 12.0, AmbientArchetype::MinibusRed);
        let (start, _) = pool_pose(&net, &pool, ambient);
        let mut world = flat_world();
        let mut manager = VehicleManager::new();
        manager.sync_ambient_proxies(&mut world, &net, &pool, start);
        let before = *manager.proxy_for_ambient(ambient).expect("proxy");
        // Two seconds of real traffic at 128 Hz: the car drives off its mark.
        for _ in 0..256 {
            pool.update(
                &net,
                crate::metamap::traffic_ai::AmbientContext::new(
                    start,
                    Vec3::NEG_Z,
                    manager.siren_clock,
                    DT,
                ),
                &[],
            );
            manager.siren_clock += DT;
            manager.sync_ambient_proxies(&mut world, &net, &pool, start);
        }
        let after = *manager.proxy_for_ambient(ambient).expect("proxy");
        assert!(
            after.center.distance(before.center) > 2.0,
            "the proxy stayed behind the moving car: {:.2} m",
            after.center.distance(before.center)
        );
        for (side_name, side) in contact_sides() {
            let entered = walks_into_hull(&world, after.center, after.yaw, after.half, side, 4.0);
            assert!(!entered, "{side_name}: the moving car became intangible");
        }
        // Streaming out: the player is 400 m away, nothing visible is left.
        assert_eq!(
            manager.sync_ambient_proxies(
                &mut world,
                &net,
                &pool,
                after.center + Vec3::new(400.0, 0.0, 0.0)
            ),
            0,
            "out-of-range cars keep no proxy"
        );
        assert!(manager.proxy_for_ambient(ambient).is_none());
    }

    /// The proxy budget bounds the work: the city fleet is never simulated just
    /// to be walk-into-able.
    #[test]
    fn the_proxy_budget_is_bounded() {
        assert!(AMBIENT_PROXY_BUDGET < 24, "the proxy fleet stays small");
        let net = LaneNetwork::from_metamap(central_v022_fixture());
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Ultra, 11);
        let lane = 0;
        for index in 0..AMBIENT_PROXY_BUDGET * 3 {
            pool.insert_ambient(lane, 4.0 + index as f32 * 3.0, AmbientArchetype::Taxi);
        }
        let focus = net.lane_center(lane).expect("lane centre");
        let mut world = flat_world();
        let mut manager = VehicleManager::new();
        let count = manager.sync_ambient_proxies(&mut world, &net, &pool, focus);
        assert_eq!(count, AMBIENT_PROXY_BUDGET, "the budget caps proxies");
        assert!(pool.vehicles().len() > AMBIENT_PROXY_BUDGET);
    }

    /// Promotion swaps the proxy for the physical hull in one call.
    #[test]
    fn promotion_transfers_the_proxy_to_the_hull_atomically() {
        let (net, mut pool, ambient) = traffic(0, 12.0, AmbientArchetype::CyberCoupe);
        let (pos, _) = pool_pose(&net, &pool, ambient);
        let mut world = flat_world();
        let mut manager = VehicleManager::new();
        manager.sync_ambient_proxies(&mut world, &net, &pool, pos);
        let proxy = *manager.proxy_for_ambient(ambient).expect("proxy");
        let rig = load_vehicle_rig(VehicleKind::CyberCoupe).expect("rig");
        let id = manager
            .adopt_ambient(&mut world, &net, &mut pool, ambient, rig)
            .expect("promotion");
        assert!(
            manager.proxy_for_ambient(ambient).is_none(),
            "the proxy must not outlive the promotion"
        );
        let actor = manager.actor(id).expect("hull");
        let kin = world.body_kinematics(actor.body).expect("kinematics");
        let hull_center = Vec3::new(pos.x, pos.y + actor.rig.collision_half.y, pos.z);
        assert!(
            kin.pos.distance(hull_center) < 0.2,
            "the hull must spawn where the proxy was: {:?} vs {hull_center:?}",
            kin.pos
        );
        for (side_name, side) in contact_sides() {
            let entered = walks_into_hull(
                &world,
                kin.pos,
                kin.rot.to_euler(glam::EulerRot::YXZ).0,
                actor.rig.collision_half,
                side,
                5.0,
            );
            assert!(
                !entered,
                "{side_name}: the promoted car lost its solid hull"
            );
        }
        let _ = proxy;
    }

    /// The ambient fallback the host offers only reachable doors on the
    /// player's own deck.
    #[test]
    fn the_ambient_carjack_candidate_checks_the_door_and_the_deck() {
        let (net, pool, ambient) = traffic(0, 12.0, AmbientArchetype::Taxi);
        let (pos, yaw) = pool_pose(&net, &pool, ambient);
        let world = flat_world();
        let manager = VehicleManager::new();
        let half = Vec3::new(
            AmbientArchetype::Taxi.half_width_m(),
            AmbientArchetype::Taxi.height_m() * 0.5,
            AmbientArchetype::Taxi.length_m() * 0.5,
        );
        let center = Vec3::new(pos.x, pos.y + half.y, pos.z);
        let door = door_sockets(center, Quat::from_rotation_y(yaw), half)[0];
        let beside = Vec3::new(door.x, pos.y, door.z);
        let candidate = manager
            .ambient_drive_candidate(&world, &net, &pool, beside)
            .expect("the door is reachable from the pavement");
        assert_eq!(candidate.ambient_id, ambient);
        assert!(
            candidate.door.distance(door) < 1e-4,
            "the candidate offers the authored door socket"
        );
        // A player on the deck 7 m above cannot carjack it.
        assert!(
            manager
                .ambient_drive_candidate(&world, &net, &pool, beside + Vec3::Y * 7.2)
                .is_none(),
            "the deck above must not offer a street car"
        );
    }
}
