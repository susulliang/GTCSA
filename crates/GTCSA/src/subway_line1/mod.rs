//! Chongqing Rail Transit `[Line 1]` Underground Subway System.
//!
//! 4 underground island-platform stations ~20 m below street level:
//!   0. 较场口 (Jiaochangkou) — West Terminal
//!   1. 解放碑 (Jiefangbei)   — CBD Central
//!   2. 小什字 (Xiaoshizi)    — NE CBD
//!   3. 朝天门 (Chaotianmen)  — East Terminal
//!
//! Each station features:
//! - Logical, straight descending MTR-style stairway (street canopy -> Upper
//!   Flight -> Mid-Level Concourse Landing -> Lower Flight -> Island Platform)
//!   with 3.8 m vertical headroom at every step and a smooth continuous ramp
//!   collider (zero fold-back, zero head-bonking, zero Z-climb).
//! - Single island platform (6.8 m wide × 64 m long) with yellow tactile edges,
//!   dark steel center columns, benches, overhead blue LED arrival boards,
//!   grungy white subway-tiled outer walls with a crimson Line 1 stripe,
//!   exposed concrete ceiling coffers, steel conduits, and continuous cool-white
//!   fluorescent light bars.
//! - Two recessed rail tracks (Eastbound toward 朝天门, Westbound toward 较场口)
//!   connected by twin enclosed underground tunnels + 44 m terminal tail bores.
//! - 3-car `sf-transit-vehicle-kit` trainsets with solid car-floor support,
//!   60-second platform arrival cadence, `E` to board/exit while stopped, and
//!   automatic forced disembark at terminal stations.

use std::f32::consts::PI;

use engine_physics::{ColliderKind, ColliderTag, HybridPhysicsWorld};
use engine_render::{
    DrawCmd, GpuMesh, LocalLightGpu, PbrMaterial, Renderer,
    mesh::{CpuMesh, Vertex},
};
use glam::{Mat4, Vec2, Vec3};

use crate::city_chunks::geography_cq;
use crate::cyber_vehicles::{UploadedModel, load_and_upload_model};

/// Number of Line 1 stations.
pub const STATION_COUNT: usize = 4;

/// Platform half-length (64 m total length fits a 40.5 m 3-car train + stair landing).
const PLATFORM_HALF_LEN: f32 = 32.0;
/// Island platform half-width (6.8 m wide island).
const PLATFORM_HALF_W: f32 = 3.4;
/// Lateral offset of the two track centerlines (+Eastbound, -Westbound).
const TRACK_LAT_M: f32 = 5.05;
/// Outer subway-tile wall lateral offset.
const OUTER_WALL_LAT_M: f32 = 7.45;
/// Track bed drop below platform deck (m).
const TRACK_DROP_M: f32 = 1.15;
/// Station ceiling height above platform deck (m).
const CEIL_HEIGHT_M: f32 = 4.45;
/// Depth of station platform below street surface (m).
const STATION_DEPTH_M: f32 = 20.0;

/// Straight MTR stairway dimensions (all measured from street mouth at `along = 0`):
/// - Street opening carved over `along in [0.0, WELL_LEN]` (12.0 m) × `lat in [-WELL_HALF_W, +WELL_HALF_W]` (3.4 m).
/// - Upper flight: `0.0 -> 15.75 m` (drops 10.0 m).
/// - Mid landing: `15.75 -> 19.25 m` (flat 3.5 m).
/// - Lower flight: `19.25 -> 35.0 m` (drops 10.0 m, landing cleanly onto the island platform!).
/// - Island platform center sits at `PLATFORM_OFFSET_ALONG = 48.0 m` (`along in [16.0 .. 80.0]`),
///   so the stair lands at platform-local `along = -13.0 m` with `45 m` of open platform ahead!
const WELL_HALF_W: f32 = 1.7;
const WELL_LEN: f32 = 12.0;
const UPPER_RUN_M: f32 = 15.75;
const MID_LANDING_M: f32 = 3.5;
const LOWER_RUN_M: f32 = 15.75;
const STAIR_END_ALONG: f32 = UPPER_RUN_M + MID_LANDING_M + LOWER_RUN_M; // 35.0 m
const PLATFORM_OFFSET_ALONG: f32 = 48.0; // platform spans [16.0 .. 80.0] from street mouth

/// Train dwell time at each station (seconds).
const DWELL_SECONDS: f32 = 16.0;
/// Target arrival cadence when player waits on a platform (seconds).
const PLATFORM_CADENCE_SECONDS: f32 = 60.0;
/// Train cruise speed in tunnels (m/s).
const TRAIN_CRUISE_SPEED: f32 = 22.0;
/// Train acceleration / braking rate (m/s²).
const TRAIN_ACCEL: f32 = 2.8;
/// Height of the train interior cabin floor above the track bed (`track_y`).
const TRAIN_FLOOR_ABOVE_TRACK_M: f32 = 1.08;

/// Static definition of the 4 Line 1 stations (`entrance_xz` is the street-level
/// MTR portal mouth, placed in building-free street/plaza pockets along CQ's
/// real SW→NE Line 1 corridor).
#[derive(Clone, Copy, Debug)]
pub struct StationSpec {
    pub index: usize,
    pub zh: &'static str,
    pub en: &'static str,
    pub entrance_xz: [f32; 2],
}

pub const STATIONS: [StationSpec; STATION_COUNT] = [
    StationSpec {
        index: 0,
        zh: "较场口",
        en: "Jiaochangkou",
        entrance_xz: [108.0, 800.0],
    },
    StationSpec {
        index: 1,
        zh: "解放碑",
        en: "Jiefangbei",
        entrance_xz: [398.0, 720.0],
    },
    StationSpec {
        index: 2,
        zh: "小什字",
        en: "Xiaoshizi",
        entrance_xz: [470.0, 570.0],
    },
    StationSpec {
        index: 3,
        zh: "朝天门",
        en: "Chaotianmen",
        // Open south arrival plaza directly in front of the Raffles City
        // podium & 8-tower sail crescent at the tip of the Yuzhong peninsula.
        entrance_xz: [1262.0, -124.0],
    },
];

/// Returns the unit horizontal forward direction (Eastbound toward 朝天门) for
/// station `i`.
pub fn station_forward_xz(i: usize) -> Vec2 {
    let p = |idx: usize| Vec2::from_array(STATIONS[idx].entrance_xz);
    let d = match i {
        0 => p(1) - p(0),
        3 => p(3) - p(2),
        k => (p(k + 1) - p(k)).normalize_or_zero() + (p(k) - p(k - 1)).normalize_or_zero(),
    };
    let n = d.normalize_or_zero();
    if n.length_squared() > 0.0 { n } else { Vec2::X }
}

/// Returns `true` if `(x, z)` falls inside any of the 4 subway entrance
/// stairwell openings (`along in [0.0, WELL_LEN]`, `|lat| <= well_half_w`).
/// Station 3 (Chaotianmen / Raffles City) uses a wider grand atrium opening.
pub fn inside_entrance_well(x: f32, z: f32, margin: f32) -> bool {
    let pt = Vec2::new(x, z);
    for (i, st) in STATIONS.iter().enumerate() {
        let c = Vec2::from_array(st.entrance_xz);
        let fwd = station_forward_xz(i);
        let right = Vec2::new(-fwd.y, fwd.x);
        let rel = pt - c;
        let along = rel.dot(fwd);
        let lat = rel.dot(right);
        let well_hw = if i == 3 { 2.8 } else { WELL_HALF_W };
        let well_len = if i == 3 { 14.0 } else { WELL_LEN };
        if along >= -margin && along <= well_len + margin && lat.abs() <= well_hw + margin {
            return true;
        }
    }
    false
}

/// Resolved runtime station geometry (grounded to actual CQ terrain height).
#[derive(Clone, Copy, Debug)]
pub struct StationRuntime {
    pub spec: StationSpec,
    pub surface_y: f32,
    pub platform_y: f32,
    pub fwd_xz: Vec2,
    pub right_xz: Vec2,
    /// World XZ center of the underground island platform (`entrance_xz + fwd * PLATFORM_OFFSET_ALONG`).
    pub platform_center_xz: Vec2,
    pub spine_s: f32,
}

impl StationRuntime {
    /// Point in entrance-local coordinates: `along = 0` is the street mouth,
    /// `along = 35` is the bottom of the stairs on the platform,
    /// `along = 48` is the center of the 64 m island platform.
    pub fn entrance_pt(&self, along: f32, lat: f32, y_rel_platform: f32) -> Vec3 {
        let p = Vec2::from_array(self.spec.entrance_xz) + self.fwd_xz * along + self.right_xz * lat;
        Vec3::new(p.x, self.platform_y + y_rel_platform, p.y)
    }

    /// Point in platform-local coordinates (`along in [-32, +32]`, `y_rel = 0` is platform deck).
    pub fn platform_pt(&self, along: f32, lat: f32, y_rel: f32) -> Vec3 {
        let p = self.platform_center_xz + self.fwd_xz * along + self.right_xz * lat;
        Vec3::new(p.x, self.platform_y + y_rel, p.y)
    }
}

/// Along-platform positions of the backlit station name boards (three per wall).
const NAME_BOARD_ALONGS: [f32; 3] = [-18.0, 0.0, 18.0];
/// Height of the station name board centre above the platform deck (m).
const NAME_BOARD_Y_REL: f32 = 3.02;
/// Along-platform station of the ticket-gate bank (mid-platform).
const GATE_BANK_ALONG: f32 = 10.5;

/// One platform ceiling light anchor (position, linear RGB, intensity, radius).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlatformLightAnchor {
    pub position: Vec3,
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
}

/// Local-light anchors for one island platform's ceiling: five pooled lights
/// alternating warm golden-amber task pools and cool slate-blue architectural
/// wash. Pure so tests can check calibration and grounding without a GPU.
pub fn platform_light_anchors(st: &StationRuntime) -> Vec<PlatformLightAnchor> {
    [-20.0f32, -8.0, 4.0, 16.0, 26.0]
        .iter()
        .enumerate()
        .map(|(li, &la)| {
            let (color, intensity) = if li % 2 == 0 {
                ([1.0, 0.78, 0.48], 1.55)
            } else {
                ([0.42, 0.68, 0.92], 1.15)
            };
            PlatformLightAnchor {
                position: st.platform_pt(la, 0.0, CEIL_HEIGHT_M - 0.7),
                color,
                intensity,
                radius: 12.5,
            }
        })
        .collect()
}

/// World-space centres of the six backlit station name boards (three along
/// each outer tiled wall, above the crimson Line 1 stripe).
#[allow(dead_code)]
pub fn station_name_board_centers(st: &StationRuntime) -> Vec<Vec3> {
    let mut out = Vec::with_capacity(NAME_BOARD_ALONGS.len() * 2);
    for &a in &NAME_BOARD_ALONGS {
        for side in [-1.0f32, 1.0] {
            out.push(st.platform_pt(a, side * (OUTER_WALL_LAT_M - 0.06), NAME_BOARD_Y_REL));
        }
    }
    out
}

/// World-space centres of the six ticket-gate pods in the mid-platform bank
/// (two symmetric groups of three leaving a 2 m centre aisle).
#[allow(dead_code)]
pub fn ticket_gate_pod_centers(st: &StationRuntime) -> Vec<Vec3> {
    [-2.55f32, -1.85, -1.15, 1.15, 1.85, 2.55]
        .iter()
        .map(|&lat| st.platform_pt(GATE_BANK_ALONG, lat, 0.52))
        .collect()
}

/// Piecewise-linear 3D spine along Line 1 (including 44 m tail tunnels at both ends).
struct LineSpine {
    pts: Vec<Vec3>,
    s_vals: Vec<f32>,
    station_s: [f32; STATION_COUNT],
}

impl LineSpine {
    fn build(stations: &[StationRuntime; STATION_COUNT]) -> Self {
        let tail_len = 44.0;
        let mut pts = Vec::with_capacity(STATION_COUNT * 3 + 2);
        let s0 = &stations[0];
        pts.push(s0.platform_pt(-(PLATFORM_HALF_LEN + tail_len), 0.0, -TRACK_DROP_M));

        let mut station_pt_indices = [0usize; STATION_COUNT];
        for (i, st) in stations.iter().enumerate() {
            pts.push(st.platform_pt(-PLATFORM_HALF_LEN, 0.0, -TRACK_DROP_M));
            station_pt_indices[i] = pts.len();
            pts.push(st.platform_pt(0.0, 0.0, -TRACK_DROP_M));
            pts.push(st.platform_pt(PLATFORM_HALF_LEN, 0.0, -TRACK_DROP_M));
        }

        let s3 = &stations[3];
        pts.push(s3.platform_pt(PLATFORM_HALF_LEN + tail_len, 0.0, -TRACK_DROP_M));

        let mut s_vals = Vec::with_capacity(pts.len());
        let mut acc = 0.0f32;
        s_vals.push(0.0);
        for w in pts.windows(2) {
            acc += (w[1] - w[0]).length();
            s_vals.push(acc);
        }
        let mut station_s = [0.0f32; STATION_COUNT];
        for i in 0..STATION_COUNT {
            station_s[i] = s_vals[station_pt_indices[i]];
        }
        Self {
            pts,
            s_vals,
            station_s,
        }
    }

    fn total_len(&self) -> f32 {
        *self.s_vals.last().unwrap_or(&0.0)
    }

    fn sample(&self, s: f32, lat: f32) -> (Vec3, Vec3, Vec3) {
        let clamped = s.clamp(0.0, self.total_len());
        let idx = match self
            .s_vals
            .binary_search_by(|v| v.partial_cmp(&clamped).unwrap_or(std::cmp::Ordering::Equal))
        {
            Ok(i) => i.min(self.pts.len() - 2),
            Err(i) => i.saturating_sub(1).min(self.pts.len() - 2),
        };
        let s0 = self.s_vals[idx];
        let s1 = self.s_vals[idx + 1];
        let t = if s1 - s0 > 1e-4 {
            ((clamped - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = self.pts[idx];
        let b = self.pts[idx + 1];
        let center = a.lerp(b, t);
        let fwd = (b - a).normalize_or_zero();
        let horiz = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
        let right = Vec3::new(-horiz.z, 0.0, horiz.x);
        (center + right * lat, fwd, right)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrainPhase {
    Running,
    Boarding { station: usize },
}

struct SubwayTrain {
    /// `+1` = Eastbound toward 朝天门 (`+TRACK_LAT_M`),
    /// `-1` = Westbound toward 较场口 (`-TRACK_LAT_M`).
    dir: i32,
    s: f32,
    speed: f32,
    phase: TrainPhase,
    dwell_timer: f32,
    next_station: usize,
}

impl SubwayTrain {
    fn new(dir: i32, start_s: f32, next_station: usize) -> Self {
        Self {
            dir,
            s: start_s,
            speed: TRAIN_CRUISE_SPEED * 0.5,
            phase: TrainPhase::Running,
            dwell_timer: 0.0,
            next_station,
        }
    }

    fn track_lat(&self) -> f32 {
        if self.dir > 0 {
            TRACK_LAT_M
        } else {
            -TRACK_LAT_M
        }
    }

    fn terminus_name(&self) -> &'static str {
        if self.dir > 0 {
            STATIONS[STATION_COUNT - 1].zh
        } else {
            STATIONS[0].zh
        }
    }

    fn is_terminal_station(&self, station_idx: usize) -> bool {
        (self.dir > 0 && station_idx == STATION_COUNT - 1) || (self.dir < 0 && station_idx == 0)
    }
}

struct GeoBuilder {
    verts: Vec<Vertex>,
    indices: Vec<u32>,
}

impl GeoBuilder {
    fn new() -> Self {
        Self {
            verts: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn push_quad(
        &mut self,
        a: Vec3,
        b: Vec3,
        c: Vec3,
        d: Vec3,
        uv_scale: f32,
        col: Option<&mut (Vec<Vec3>, Vec<[u32; 3]>)>,
    ) {
        let e1 = b - a;
        let e2 = d - a;
        let n = e1.cross(e2).normalize_or_zero();
        let n = if n.length_squared() > 0.0 { n } else { Vec3::Y };
        let t = e1.normalize_or_zero();
        let t_arr = if t.length_squared() > 0.0 {
            [t.x, t.y, t.z, 1.0]
        } else {
            [1.0, 0.0, 0.0, 1.0]
        };
        let u_len = e1.length() / uv_scale.max(0.2);
        let v_len = e2.length() / uv_scale.max(0.2);
        let uvs = [[0.0, 0.0], [u_len, 0.0], [u_len, v_len], [0.0, v_len]];
        let base = self.verts.len() as u32;
        for (p, uv) in [a, b, c, d].into_iter().zip(uvs) {
            self.verts.push(Vertex {
                pos: p.into(),
                normal: n.into(),
                uv,
                tangent: t_arr,
            });
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        // Double-sided: duplicate the quad with a flipped normal and reversed
        // winding so no wall, pillar or roof ever renders see-through from
        // behind (box/quad winding is not guaranteed outward everywhere).
        let base_b = self.verts.len() as u32;
        for (p, uv) in [a, b, c, d].into_iter().zip(uvs) {
            self.verts.push(Vertex {
                pos: p.into(),
                normal: (-n).into(),
                uv,
                tangent: t_arr,
            });
        }
        self.indices.extend_from_slice(&[
            base_b,
            base_b + 2,
            base_b + 1,
            base_b,
            base_b + 3,
            base_b + 2,
        ]);
        if let Some((cv, ci)) = col {
            let cb = cv.len() as u32;
            cv.extend_from_slice(&[a, b, c, d]);
            ci.push([cb, cb + 1, cb + 2]);
            ci.push([cb, cb + 2, cb + 3]);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_box(
        &mut self,
        center: Vec3,
        fwd: Vec3,
        right: Vec3,
        up: Vec3,
        hf: f32,
        hr: f32,
        hu: f32,
        uv_scale: f32,
        mut col: Option<&mut (Vec<Vec3>, Vec<[u32; 3]>)>,
    ) {
        let p = |sf: f32, sr: f32, su: f32| {
            center + fwd * (sf * hf) + right * (sr * hr) + up * (su * hu)
        };
        self.push_quad(
            p(-1., -1., 1.),
            p(1., -1., 1.),
            p(1., 1., 1.),
            p(-1., 1., 1.),
            uv_scale,
            col.as_deref_mut(),
        );
        self.push_quad(
            p(-1., 1., -1.),
            p(1., 1., -1.),
            p(1., -1., -1.),
            p(-1., -1., -1.),
            uv_scale,
            col.as_deref_mut(),
        );
        self.push_quad(
            p(1., -1., -1.),
            p(1., 1., -1.),
            p(1., 1., 1.),
            p(1., -1., 1.),
            uv_scale,
            col.as_deref_mut(),
        );
        self.push_quad(
            p(-1., 1., -1.),
            p(-1., -1., -1.),
            p(-1., -1., 1.),
            p(-1., 1., 1.),
            uv_scale,
            col.as_deref_mut(),
        );
        self.push_quad(
            p(1., 1., -1.),
            p(-1., 1., -1.),
            p(-1., 1., 1.),
            p(1., 1., 1.),
            uv_scale,
            col.as_deref_mut(),
        );
        self.push_quad(
            p(-1., -1., -1.),
            p(1., -1., -1.),
            p(1., -1., 1.),
            p(-1., -1., 1.),
            uv_scale,
            col.as_deref_mut(),
        );
    }

    /// Emits a sloped slab (floor/ceiling/side wall) running from `p0` to `p1`
    /// with width `2 * half_w` along `right` and vertical thickness `thick`.
    #[allow(clippy::too_many_arguments)]
    fn push_sloped_slab(
        &mut self,
        p0: Vec3,
        p1: Vec3,
        right: Vec3,
        half_w: f32,
        thick: f32,
        uv_scale: f32,
        mut col: Option<&mut (Vec<Vec3>, Vec<[u32; 3]>)>,
    ) {
        let up = Vec3::Y * thick;
        let r = right * half_w;
        // Top walkable/visible face
        self.push_quad(p0 - r, p1 - r, p1 + r, p0 + r, uv_scale, col.as_deref_mut());
        // Bottom soffit face
        self.push_quad(
            p0 + r - up,
            p1 + r - up,
            p1 - r - up,
            p0 - r - up,
            uv_scale,
            None,
        );
    }

    fn upload(self, renderer: &mut Renderer, label: &str) -> Option<usize> {
        if self.indices.is_empty() {
            return None;
        }
        let mesh = CpuMesh {
            verts: self.verts,
            indices: self.indices,
        };
        Some(renderer.add_mesh(GpuMesh::from_cpu(&renderer.ctx.device, label, &mesh)))
    }
}

struct StaticBatch {
    mesh_id: usize,
    material_id: usize,
    tint: Vec3,
    cast_shadow: bool,
}

/// Result returned by [`SubwayLine1::step`] each frame.
#[derive(Clone, Debug, Default)]
pub struct SubwayStepOutcome {
    /// When the player is riding a train, lock player feet to this position.
    pub ride_player_pos: Option<Vec3>,
    /// When walking freely inside a stopped train car, support player feet at this Y
    /// so they never fall through the car floor onto the tracks.
    pub car_floor_support_y: Option<f32>,
    /// When the train forces the player off at a terminal station, teleport here.
    pub forced_exit_pos: Option<Vec3>,
    /// Optional one-shot HUD toast message.
    pub toast: Option<String>,
    /// Optional live HUD interaction/status prompt.
    pub prompt: Option<String>,
}

/// Live Line 1 underground subway system.
pub struct SubwayLine1 {
    pub stations: [StationRuntime; STATION_COUNT],
    spine: LineSpine,
    static_batches: Vec<StaticBatch>,
    station_lights: Vec<(Vec3, [f32; 4], f32)>,
    lead_car: Option<UploadedModel>,
    mid_car: Option<UploadedModel>,
    trains: [SubwayTrain; 2],
    /// Index of the train the player is currently riding (`0` = Eastbound, `1` = Westbound).
    pub riding_train: Option<usize>,
    waiting_station: Option<usize>,
    platform_wait_timer: f32,
}

impl SubwayLine1 {
    pub fn load(renderer: &mut Renderer, physics: &mut HybridPhysicsWorld) -> Self {
        let mut stations = [StationRuntime {
            spec: STATIONS[0],
            surface_y: 80.0,
            platform_y: 60.0,
            fwd_xz: Vec2::X,
            right_xz: Vec2::Y,
            platform_center_xz: Vec2::ZERO,
            spine_s: 0.0,
        }; STATION_COUNT];

        for i in 0..STATION_COUNT {
            let spec = STATIONS[i];
            let mut sy = if i == 3 {
                // Outside the 768x896 m inner slice: sample the walled-city DEM
                // so Chaotianmen sits flush on the Raffles City peninsula plaza.
                crate::city_chunks::walled_city::terrain_y(spec.entrance_xz[0], spec.entrance_xz[1])
            } else {
                geography_cq::terrain_y(spec.entrance_xz[0], spec.entrance_xz[1])
            };
            // Keep 解放碑 MTR entrance flush with the Jiefangbei plaza deck (81.02 m).
            if i == 1 {
                sy = sy.max(81.02);
            }
            let py = sy - STATION_DEPTH_M;
            let fwd = station_forward_xz(i);
            let right = Vec2::new(-fwd.y, fwd.x);
            let platform_center_xz =
                Vec2::from_array(spec.entrance_xz) + fwd * PLATFORM_OFFSET_ALONG;
            stations[i] = StationRuntime {
                spec,
                surface_y: sy,
                platform_y: py,
                fwd_xz: fwd,
                right_xz: right,
                platform_center_xz,
                spine_s: 0.0,
            };
        }

        let spine = LineSpine::build(&stations);
        for i in 0..STATION_COUNT {
            stations[i].spine_s = spine.station_s[i];
        }

        // Register rich, low-glare MTR underground PBR materials
        let mat_concrete = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.14, 0.15, 0.165),
            0.78,
            0.04,
        ));
        let mat_grime = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.085, 0.085, 0.09),
            0.86,
            0.06,
        ));
        let mat_tile = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.26, 0.25, 0.235),
            0.54,
            0.06,
        ));
        let mat_yellow_tactile = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.82, 0.60, 0.06),
            0.52,
            0.0,
        ));
        let mat_line1_red = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.66, 0.085, 0.095),
            0.40,
            0.10,
        ));
        let mat_dark_steel = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.08, 0.095, 0.115),
            0.38,
            0.80,
        ));
        let mat_rail_steel = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.46, 0.48, 0.50),
            0.30,
            0.90,
        ));
        let mat_glass = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.18, 0.26, 0.32),
            0.14,
            0.18,
        ));
        let mat_fluorescent = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.92, 0.76, 0.52),
            0.32,
            0.0,
        ));
        let mat_led_blue = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.10, 0.46, 0.82),
            0.24,
            0.0,
        ));

        let mat_pearl = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.46, 0.45, 0.43),
            0.46,
            0.35,
        ));
        let mat_aqua = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.20, 0.44, 0.54),
            0.14,
            0.22,
        ));
        let mat_cyan = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.18, 0.62, 0.78),
            0.24,
            0.06,
        ));
        let mut g_concrete = GeoBuilder::new();
        let mut g_grime = GeoBuilder::new();
        let mut g_tile = GeoBuilder::new();
        let mut g_yellow = GeoBuilder::new();
        let mut g_red = GeoBuilder::new();
        let mut g_steel = GeoBuilder::new();
        let mut g_rail = GeoBuilder::new();
        let mut g_glass = GeoBuilder::new();
        let mut g_fluor = GeoBuilder::new();
        let mut g_led = GeoBuilder::new();
        let mut g_pearl = GeoBuilder::new();
        let mut g_aqua = GeoBuilder::new();
        let mut g_cyan = GeoBuilder::new();
        let mut col_data: (Vec<Vec3>, Vec<[u32; 3]>) = (Vec::new(), Vec::new());
        let mut station_lights: Vec<(Vec3, [f32; 4], f32)> = Vec::new();

        // 1. Build all 4 underground island-platform stations + straight MTR stairways
        for st in &stations {
            let fwd = Vec3::new(st.fwd_xz.x, 0.0, st.fwd_xz.y);
            let right = Vec3::new(st.right_xz.x, 0.0, st.right_xz.y);
            let up = Vec3::Y;

            // --- Underground Island Platform (`platform_local along in [-32, +32]`) ---
            g_concrete.push_box(
                st.platform_pt(0.0, 0.0, -TRACK_DROP_M * 0.5),
                fwd,
                right,
                up,
                PLATFORM_HALF_LEN,
                PLATFORM_HALF_W,
                TRACK_DROP_M * 0.5,
                3.0,
                Some(&mut col_data),
            );

            // Yellow tactile safety strips along both platform edges
            for side in [-1.0f32, 1.0] {
                g_yellow.push_box(
                    st.platform_pt(0.0, side * (PLATFORM_HALF_W - 0.30), 0.015),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN - 0.4,
                    0.28,
                    0.015,
                    1.0,
                    None,
                );
            }

            // Track bed ballast floor
            g_grime.push_box(
                st.platform_pt(0.0, 0.0, -TRACK_DROP_M - 0.25),
                fwd,
                right,
                up,
                PLATFORM_HALF_LEN + 1.0,
                OUTER_WALL_LAT_M + 0.5,
                0.25,
                4.0,
                Some(&mut col_data),
            );

            // Outer subway-tiled tunnel walls (left & right) with crimson Line 1 stripe
            for side in [-1.0f32, 1.0] {
                let wall_lat = side * (OUTER_WALL_LAT_M + 0.25);
                g_grime.push_box(
                    st.platform_pt(0.0, wall_lat, -TRACK_DROP_M + 0.65),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN,
                    0.25,
                    0.65,
                    3.0,
                    Some(&mut col_data),
                );
                g_tile.push_box(
                    st.platform_pt(0.0, wall_lat, 1.55),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN,
                    0.25,
                    1.65,
                    2.0,
                    Some(&mut col_data),
                );
                g_red.push_box(
                    st.platform_pt(0.0, side * (OUTER_WALL_LAT_M - 0.03), 2.35),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN - 0.5,
                    0.04,
                    0.22,
                    4.0,
                    None,
                );
                g_steel.push_box(
                    st.platform_pt(0.0, side * (OUTER_WALL_LAT_M - 0.04), 2.60),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN - 0.5,
                    0.03,
                    0.05,
                    4.0,
                    None,
                );
                g_steel.push_box(
                    st.platform_pt(0.0, side * (OUTER_WALL_LAT_M - 0.04), 2.10),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN - 0.5,
                    0.03,
                    0.05,
                    4.0,
                    None,
                );
                g_grime.push_box(
                    st.platform_pt(0.0, wall_lat, CEIL_HEIGHT_M - 0.45),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN,
                    0.28,
                    0.60,
                    3.0,
                    None,
                );
            }

            // Platform ceiling: split cleanly around the descending stair shaft
            // (`platform_local along in [-32.0 .. -13.0], lat in [-1.85 .. +1.85]`)
            // so the stairs enter the platform with full headroom and zero blocking ceiling!
            // 1) Forward full-width ceiling (`along in [-12.5 .. +32.0]`)
            g_concrete.push_box(
                st.platform_pt(9.75, 0.0, CEIL_HEIGHT_M + 0.35),
                fwd,
                right,
                up,
                22.25,
                OUTER_WALL_LAT_M + 0.4,
                0.35,
                4.0,
                None,
            );
            let is_raffles = st.spec.index == 3;
            let well_hw = if is_raffles { 2.8 } else { WELL_HALF_W };
            let well_len = if is_raffles { 14.0 } else { WELL_LEN };

            // 2) Side ceiling strips beside the descending stair shaft (`along in [-32.0 .. -12.5]`)
            for side in [-1.0f32, 1.0] {
                let inner = well_hw + 0.18;
                let outer = OUTER_WALL_LAT_M + 0.4;
                g_concrete.push_box(
                    st.platform_pt(-22.25, side * ((inner + outer) * 0.5), CEIL_HEIGHT_M + 0.35),
                    fwd,
                    right,
                    up,
                    9.75,
                    (outer - inner) * 0.5,
                    0.35,
                    4.0,
                    None,
                );
            }

            // Transverse concrete ceiling coffer beams (ahead of stair landing) + conduits
            let mut beam_a = -10.0f32;
            while beam_a <= PLATFORM_HALF_LEN - 4.0 {
                g_concrete.push_box(
                    st.platform_pt(beam_a, 0.0, CEIL_HEIGHT_M - 0.18),
                    fwd,
                    right,
                    up,
                    0.35,
                    OUTER_WALL_LAT_M,
                    0.22,
                    2.0,
                    None,
                );
                beam_a += 8.0;
            }
            for pipe_lat in [-3.6f32, 3.6] {
                g_steel.push_box(
                    st.platform_pt(0.0, pipe_lat, CEIL_HEIGHT_M - 0.30),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN - 1.0,
                    0.07,
                    0.07,
                    3.0,
                    None,
                );
            }

            // Continuous cool-white fluorescent strip lights along both platform edges
            for side in [-1.0f32, 1.0] {
                g_steel.push_box(
                    st.platform_pt(0.0, side * 3.05, CEIL_HEIGHT_M - 0.34),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN - 1.5,
                    0.18,
                    0.06,
                    2.0,
                    None,
                );
                g_fluor.push_box(
                    st.platform_pt(0.0, side * 3.05, CEIL_HEIGHT_M - 0.42),
                    fwd,
                    right,
                    up,
                    PLATFORM_HALF_LEN - 2.0,
                    0.12,
                    0.04,
                    2.0,
                    None,
                );
            }

            // Center island dark steel columns + crimson plaques + benches (ahead of stair landing `-13.0`)
            for &ca in &[-4.0f32, 4.0, 12.0, 20.0, 27.0] {
                g_steel.push_box(
                    st.platform_pt(ca, 0.0, CEIL_HEIGHT_M * 0.5),
                    fwd,
                    right,
                    up,
                    0.28,
                    0.28,
                    CEIL_HEIGHT_M * 0.5,
                    2.0,
                    Some(&mut col_data),
                );
                g_red.push_box(
                    st.platform_pt(ca, 0.0, 2.25),
                    fwd,
                    right,
                    up,
                    0.31,
                    0.32,
                    0.14,
                    1.0,
                    None,
                );
            }
            for &ba in &[0.0f32, 8.0, 16.0] {
                g_steel.push_box(
                    st.platform_pt(ba, 0.0, 0.46),
                    fwd,
                    right,
                    up,
                    1.35,
                    0.42,
                    0.06,
                    1.0,
                    Some(&mut col_data),
                );
                g_grime.push_box(
                    st.platform_pt(ba, 0.0, 0.22),
                    fwd,
                    right,
                    up,
                    1.10,
                    0.34,
                    0.22,
                    1.0,
                    None,
                );
            }

            // Hanging overhead blue LED arrival boards
            for &sa in &[-8.0f32, 14.0] {
                g_steel.push_box(
                    st.platform_pt(sa, 0.0, CEIL_HEIGHT_M - 0.85),
                    fwd,
                    right,
                    up,
                    0.14,
                    1.35,
                    0.38,
                    1.0,
                    None,
                );
                g_led.push_box(
                    st.platform_pt(sa, 0.0, CEIL_HEIGHT_M - 0.85),
                    fwd,
                    right,
                    up,
                    0.16,
                    1.22,
                    0.26,
                    1.0,
                    None,
                );
            }

            // Station end headwalls framing the twin tunnel portals
            for end_sign in [-1.0f32, 1.0] {
                let ea = end_sign * (PLATFORM_HALF_LEN + 0.4);
                g_grime.push_box(
                    st.platform_pt(ea, 0.0, (CEIL_HEIGHT_M - TRACK_DROP_M) * 0.5),
                    fwd,
                    right,
                    up,
                    0.45,
                    PLATFORM_HALF_W - 0.35,
                    (CEIL_HEIGHT_M + TRACK_DROP_M) * 0.5,
                    3.0,
                    Some(&mut col_data),
                );
                g_grime.push_box(
                    st.platform_pt(ea, 0.0, CEIL_HEIGHT_M - 0.25),
                    fwd,
                    right,
                    up,
                    0.45,
                    OUTER_WALL_LAT_M + 0.3,
                    0.45,
                    3.0,
                    None,
                );
            }

            // Moody alternating MTR point lights along platform (warm amber / cool slate-blue)
            for anchor in platform_light_anchors(st) {
                station_lights.push((
                    anchor.position,
                    [
                        anchor.color[0],
                        anchor.color[1],
                        anchor.color[2],
                        anchor.intensity,
                    ],
                    anchor.radius,
                ));
            }
            // Subtle cool slate-blue wall-wash accents along outer tiled bays so the
            // crimson Line 1 stripe and name boards have sculpted architectural depth.
            for &(wa, side) in &[(-14.0f32, -1.0f32), (0.0, 1.0), (16.0, -1.0)] {
                station_lights.push((
                    st.platform_pt(wa, side * 5.2, CEIL_HEIGHT_M - 0.65),
                    [0.42, 0.68, 0.92, 0.75],
                    10.5,
                ));
            }

            // v0.3.1 WS-P3C: backlit station name boards on both tiled walls
            // (porcelain panel + crimson Line 1 stripe + white light strip).
            for &a in &NAME_BOARD_ALONGS {
                for side in [-1.0f32, 1.0] {
                    let lat = side * (OUTER_WALL_LAT_M - 0.06);
                    g_pearl.push_box(
                        st.platform_pt(a, lat, NAME_BOARD_Y_REL),
                        fwd,
                        right,
                        up,
                        2.6,
                        0.06,
                        0.40,
                        2.0,
                        None,
                    );
                    g_red.push_box(
                        st.platform_pt(a, lat - side * 0.065, NAME_BOARD_Y_REL),
                        fwd,
                        right,
                        up,
                        2.5,
                        0.015,
                        0.07,
                        1.0,
                        None,
                    );
                    g_fluor.push_box(
                        st.platform_pt(a, lat - side * 0.085, NAME_BOARD_Y_REL + 0.22),
                        fwd,
                        right,
                        up,
                        2.3,
                        0.012,
                        0.06,
                        1.0,
                        None,
                    );
                }
            }

            // Ticket gate bank on the mid-platform (decorative pods with glass
            // paddle flaps and blue LED indicators, leaving a clear centre aisle).
            for lat in [-2.55f32, -1.85, -1.15, 1.15, 1.85, 2.55] {
                g_steel.push_box(
                    st.platform_pt(GATE_BANK_ALONG, lat, 0.52),
                    fwd,
                    right,
                    up,
                    0.46,
                    0.17,
                    0.52,
                    1.0,
                    None,
                );
                g_steel.push_box(
                    st.platform_pt(GATE_BANK_ALONG, lat, 1.06),
                    fwd,
                    right,
                    up,
                    0.30,
                    0.12,
                    0.04,
                    1.0,
                    None,
                );
                g_led.push_box(
                    st.platform_pt(GATE_BANK_ALONG, lat, 1.11),
                    fwd,
                    right,
                    up,
                    0.24,
                    0.07,
                    0.015,
                    1.0,
                    None,
                );
            }
            for lat in [-2.2f32, -1.5, 1.5, 2.2] {
                g_glass.push_box(
                    st.platform_pt(GATE_BANK_ALONG, lat, 0.70),
                    fwd,
                    right,
                    up,
                    0.30,
                    0.04,
                    0.18,
                    1.0,
                    None,
                );
            }
            // Two ticket vending machines flanking the stair landing.
            for side in [-1.0f32, 1.0] {
                let vm_lat = side * (PLATFORM_HALF_W - 0.42);
                g_steel.push_box(
                    st.platform_pt(-9.6, vm_lat, 0.50),
                    fwd,
                    right,
                    up,
                    0.42,
                    0.26,
                    0.50,
                    1.0,
                    None,
                );
                g_led.push_box(
                    st.platform_pt(-9.6, vm_lat - side * 0.27, 0.86),
                    fwd,
                    right,
                    up,
                    0.30,
                    0.012,
                    0.14,
                    1.0,
                    None,
                );
            }

            // --- 2. Entrance & Stairway (`along 0.0 -> 35.0`) ---
            let h_drop = st.surface_y - st.platform_y; // ~20.0 m
            let mid_y_rel = h_drop * 0.5;

            // Paved sidewalk/plaza collar apron sealing around the carved terrain cutout
            // (wider pearl-concrete plaza apron at Raffles City to seal the 32 m DEM cutout)
            let apron_ext = if is_raffles { 24.0f32 } else { 9.0f32 };
            let apron_t = 0.24f32;
            g_concrete.push_box(
                st.entrance_pt(-apron_ext * 0.5, 0.0, h_drop - apron_t * 0.5),
                fwd,
                right,
                up,
                apron_ext * 0.5,
                well_hw + apron_ext,
                apron_t * 0.5,
                3.0,
                Some(&mut col_data),
            );
            g_concrete.push_box(
                st.entrance_pt(well_len + apron_ext * 0.5, 0.0, h_drop - apron_t * 0.5),
                fwd,
                right,
                up,
                apron_ext * 0.5,
                well_hw + apron_ext,
                apron_t * 0.5,
                3.0,
                Some(&mut col_data),
            );
            for side in [-1.0f32, 1.0] {
                g_concrete.push_box(
                    st.entrance_pt(
                        well_len * 0.5,
                        side * (well_hw + apron_ext * 0.5),
                        h_drop - apron_t * 0.5,
                    ),
                    fwd,
                    right,
                    up,
                    well_len * 0.5,
                    apron_ext * 0.5,
                    apron_t * 0.5,
                    3.0,
                    Some(&mut col_data),
                );
            }

            if is_raffles {
                // === Chaotianmen (Raffles City) Sail-Arch Glass Pavilion ===
                // Distinct curved champagne-steel ribs, overhanging crystal prow,
                // cool cyan LED arch spine, and slim crimson Line 1 wayfinding blade.
                let rib_stations = [0.0f32, 3.5, 7.0, 10.5, well_len];
                let rib_heights = [5.1f32, 4.65, 4.2, 3.75, 3.35];
                for (&ra, &rh) in rib_stations.iter().zip(rib_heights.iter()) {
                    let spread = well_hw + 0.35;
                    // Slanted sail side legs rising slightly inward to an arched crown
                    for side in [-1.0f32, 1.0] {
                        let base = st.entrance_pt(ra, side * (spread + 0.25), h_drop);
                        let crown = st.entrance_pt(ra - 0.55, side * (spread * 0.55), h_drop + rh);
                        let dir = (crown - base).normalize_or_zero();
                        let len = (crown - base).length();
                        let r_orth = dir.cross(fwd).normalize_or_zero();
                        g_pearl.push_box(
                            (base + crown) * 0.5,
                            dir,
                            r_orth,
                            fwd,
                            len * 0.52,
                            0.18,
                            0.16,
                            1.5,
                            Some(&mut col_data),
                        );
                    }
                    // Arched transverse sail rib spanning the crown
                    g_pearl.push_box(
                        st.entrance_pt(ra - 0.55, 0.0, h_drop + rh),
                        fwd,
                        right,
                        up,
                        0.18,
                        spread * 0.58 + 0.16,
                        0.18,
                        1.5,
                        None,
                    );
                }
                // Sweeping sloped crystal canopy roof panels + cyan spine cove LED
                let p_front = st.entrance_pt(-1.6, 0.0, h_drop + 5.30);
                let p_rear = st.entrance_pt(well_len + 0.4, 0.0, h_drop + 3.45);
                g_aqua.push_sloped_slab(p_front, p_rear, right, well_hw + 0.45, 0.09, 2.0, None);
                let s_dir = (p_rear - p_front).normalize_or_zero();
                let s_len = (p_rear - p_front).length();
                g_cyan.push_box(
                    (p_front + p_rear) * 0.5 - up * 0.16,
                    s_dir,
                    right,
                    up,
                    s_len * 0.48,
                    0.18,
                    0.06,
                    2.0,
                    None,
                );
                // Side aqua-glass curtain walls & rear crystal bulkhead
                for side in [-1.0f32, 1.0] {
                    let sl = side * (well_hw + 0.22);
                    g_aqua.push_box(
                        st.entrance_pt(well_len * 0.5, sl, h_drop + 1.85),
                        fwd,
                        right,
                        up,
                        well_len * 0.5 - 0.2,
                        0.05,
                        1.75,
                        2.0,
                        Some(&mut col_data),
                    );
                    // Low terrazzo parapet kerb flanking the sunken mouth
                    g_pearl.push_box(
                        st.entrance_pt(well_len * 0.5, side * (well_hw + 0.35), h_drop + 0.38),
                        fwd,
                        right,
                        up,
                        well_len * 0.5 + 0.2,
                        0.22,
                        0.42,
                        2.0,
                        Some(&mut col_data),
                    );
                }
                g_aqua.push_box(
                    st.entrance_pt(well_len, 0.0, h_drop + 1.7),
                    fwd,
                    right,
                    up,
                    0.08,
                    well_hw + 0.32,
                    1.7,
                    2.0,
                    Some(&mut col_data),
                );
                // Slim refined crimson Line 1 wayfinding blade suspended below the front prow
                g_red.push_box(
                    st.entrance_pt(-1.35, 0.0, h_drop + 4.45),
                    fwd,
                    right,
                    up,
                    0.10,
                    well_hw * 0.85,
                    0.22,
                    2.0,
                    None,
                );
                // Twin warm architectural uplight bollards flanking the entrance mouth
                for side in [-1.0f32, 1.0] {
                    g_pearl.push_box(
                        st.entrance_pt(-1.2, side * (well_hw + 1.25), h_drop + 0.55),
                        fwd,
                        right,
                        up,
                        0.16,
                        0.16,
                        0.55,
                        1.0,
                        Some(&mut col_data),
                    );
                    g_cyan.push_box(
                        st.entrance_pt(-1.2, side * (well_hw + 1.25), h_drop + 1.12),
                        fwd,
                        right,
                        up,
                        0.17,
                        0.17,
                        0.06,
                        1.0,
                        None,
                    );
                }
                station_lights.push((
                    st.entrance_pt(1.5, 0.0, h_drop + 4.1),
                    [0.42, 0.68, 0.92, 1.65],
                    12.5,
                ));
                station_lights.push((
                    st.entrance_pt(8.5, 0.0, h_drop + 3.0),
                    [1.0, 0.78, 0.48, 1.85],
                    11.5,
                ));
            } else {
                // Street-level MTR Covered Glass & Steel Canopy (`along in [0.0 .. WELL_LEN]`)
                // Solid opaque roof trim/frame with recessed glazing and warm interior stairwell glow.
                let canopy_h = 3.2;
                let frame_lat = well_hw + 0.14;
                for side in [-1.0f32, 1.0] {
                    let sl = side * frame_lat;
                    let glass_lat = side * (frame_lat + 0.02);
                    // Recessed glass curtain wall tucked inside the mullion frame
                    g_glass.push_box(
                        st.entrance_pt(
                            well_len * 0.5,
                            glass_lat,
                            h_drop + 0.36 + (canopy_h - 0.54) * 0.5,
                        ),
                        fwd,
                        right,
                        up,
                        well_len * 0.5 - 0.18,
                        0.03,
                        (canopy_h - 0.54) * 0.5,
                        2.0,
                        Some(&mut col_data),
                    );
                    // Solid steel lower sill curb (seals glass-to-plaza seam cleanly)
                    g_steel.push_box(
                        st.entrance_pt(well_len * 0.5, sl, h_drop + 0.18),
                        fwd,
                        right,
                        up,
                        well_len * 0.5 + 0.12,
                        0.15,
                        0.18,
                        2.0,
                        Some(&mut col_data),
                    );
                    // Mid-height horizontal transom rail
                    g_steel.push_box(
                        st.entrance_pt(well_len * 0.5, sl, h_drop + 1.55),
                        fwd,
                        right,
                        up,
                        well_len * 0.5 + 0.08,
                        0.11,
                        0.055,
                        2.0,
                        None,
                    );
                    // Upper horizontal header rail beneath roof fascia
                    g_steel.push_box(
                        st.entrance_pt(well_len * 0.5, sl, h_drop + canopy_h - 0.09),
                        fwd,
                        right,
                        up,
                        well_len * 0.5 + 0.12,
                        0.14,
                        0.09,
                        2.0,
                        None,
                    );
                    // Vertical steel structural columns framing each glazing bay
                    for &pa in &[0.0f32, 3.0, 6.0, 9.0, well_len] {
                        g_steel.push_box(
                            st.entrance_pt(pa, sl, h_drop + canopy_h * 0.5),
                            fwd,
                            right,
                            up,
                            0.13,
                            0.14,
                            canopy_h * 0.5,
                            1.0,
                            Some(&mut col_data),
                        );
                    }
                    // Opaque outer roof fascia / drip-edge trim along each side
                    g_steel.push_box(
                        st.entrance_pt(
                            well_len * 0.5,
                            side * (well_hw + 0.36),
                            h_drop + canopy_h + 0.18,
                        ),
                        fwd,
                        right,
                        up,
                        well_len * 0.5 + 0.44,
                        0.12,
                        0.26,
                        2.0,
                        None,
                    );
                }
                // Rear glass wall recessed inside solid steel sill, transom & cornice
                g_glass.push_box(
                    st.entrance_pt(
                        well_len + 0.02,
                        0.0,
                        h_drop + 0.36 + (canopy_h - 0.54) * 0.5,
                    ),
                    fwd,
                    right,
                    up,
                    0.04,
                    well_hw + 0.06,
                    (canopy_h - 0.54) * 0.5,
                    2.0,
                    Some(&mut col_data),
                );
                g_steel.push_box(
                    st.entrance_pt(well_len, 0.0, h_drop + 0.18),
                    fwd,
                    right,
                    up,
                    0.15,
                    well_hw + 0.28,
                    0.18,
                    2.0,
                    Some(&mut col_data),
                );
                g_steel.push_box(
                    st.entrance_pt(well_len, 0.0, h_drop + 1.55),
                    fwd,
                    right,
                    up,
                    0.11,
                    well_hw + 0.22,
                    0.055,
                    2.0,
                    None,
                );
                g_steel.push_box(
                    st.entrance_pt(well_len + 0.26, 0.0, h_drop + canopy_h + 0.18),
                    fwd,
                    right,
                    up,
                    0.14,
                    well_hw + 0.48,
                    0.26,
                    2.0,
                    None,
                );
                // Solid opaque canopy roof deck + recessed soffit ceiling
                g_steel.push_box(
                    st.entrance_pt(well_len * 0.5, 0.0, h_drop + canopy_h + 0.24),
                    fwd,
                    right,
                    up,
                    well_len * 0.5 + 0.38,
                    well_hw + 0.36,
                    0.16,
                    2.0,
                    None,
                );
                g_concrete.push_box(
                    st.entrance_pt(well_len * 0.5, 0.0, h_drop + canopy_h + 0.02),
                    fwd,
                    right,
                    up,
                    well_len * 0.5 + 0.18,
                    well_hw + 0.14,
                    0.06,
                    2.0,
                    None,
                );
                // Framed front Line 1 crimson fascia sign band inside dark-steel top/bottom/side channels
                g_steel.push_box(
                    st.entrance_pt(-0.34, 0.0, h_drop + canopy_h + 0.18),
                    fwd,
                    right,
                    up,
                    0.18,
                    well_hw + 0.48,
                    0.26,
                    2.0,
                    None,
                );
                g_steel.push_box(
                    st.entrance_pt(-0.34, 0.0, h_drop + canopy_h - 0.16),
                    fwd,
                    right,
                    up,
                    0.18,
                    well_hw + 0.48,
                    0.09,
                    2.0,
                    None,
                );
                for side in [-1.0f32, 1.0] {
                    g_steel.push_box(
                        st.entrance_pt(-0.34, side * (well_hw + 0.38), h_drop + canopy_h - 0.01),
                        fwd,
                        right,
                        up,
                        0.18,
                        0.10,
                        0.26,
                        1.0,
                        None,
                    );
                }
                g_red.push_box(
                    st.entrance_pt(-0.46, 0.0, h_drop + canopy_h + 0.02),
                    fwd,
                    right,
                    up,
                    0.07,
                    well_hw + 0.28,
                    0.16,
                    2.0,
                    None,
                );
                // Threshold coping lip at street mouth (`along = -0.22`) to seat flush against paving
                g_concrete.push_box(
                    st.entrance_pt(-0.22, 0.0, h_drop + 0.01),
                    fwd,
                    right,
                    up,
                    0.24,
                    well_hw + 0.28,
                    0.04,
                    2.0,
                    None,
                );
                // Recessed overhead light troughs along canopy ceiling
                for &side in &[-0.55f32, 0.55] {
                    g_fluor.push_box(
                        st.entrance_pt(well_len * 0.46, side, h_drop + canopy_h - 0.05),
                        fwd,
                        right,
                        up,
                        well_len * 0.40,
                        0.16,
                        0.035,
                        2.0,
                        None,
                    );
                }
                // Warm interior stairwell down-light pool so stairs visibly glow from street level
                station_lights.push((
                    st.entrance_pt(1.6, 0.0, h_drop + canopy_h - 0.35),
                    [1.0, 0.78, 0.48, 2.1],
                    11.0,
                ));
                station_lights.push((
                    st.entrance_pt(4.8, 0.0, h_drop + canopy_h - 0.75),
                    [1.0, 0.76, 0.46, 1.65],
                    10.5,
                ));
                station_lights.push((
                    st.entrance_pt(9.0, 0.0, h_drop - 1.2),
                    [1.0, 0.74, 0.44, 1.35],
                    10.0,
                ));
            }

            // Helper: emit visual steps (no jagged per-step collider) + one smooth sloped
            // concrete ramp collider so walking up/down is 100% butter-smooth!
            let stair_hw = well_hw - 0.08;
            let n_upper = if is_raffles { 36usize } else { 45usize };
            let upper_step_run = UPPER_RUN_M / n_upper as f32;
            let upper_step_rise = (h_drop - mid_y_rel) / n_upper as f32;
            for k in 0..n_upper {
                let a = (k as f32 + 0.5) * upper_step_run;
                let top = h_drop - (k as f32 + 1.0) * upper_step_rise;
                g_concrete.push_box(
                    st.entrance_pt(a, 0.0, top - upper_step_rise * 0.55),
                    fwd,
                    right,
                    up,
                    upper_step_run * 0.55,
                    stair_hw,
                    upper_step_rise * 0.55,
                    1.0,
                    None,
                );
                if k == 0 || k + 1 == n_upper || k % 5 == 0 {
                    g_yellow.push_box(
                        st.entrance_pt(a - upper_step_run * 0.42, 0.0, top + 0.008),
                        fwd,
                        right,
                        up,
                        0.045,
                        stair_hw - 0.06,
                        0.008,
                        1.0,
                        None,
                    );
                }
            }
            // Smooth continuous ramp collider for Upper Flight (`0.0 -> UPPER_RUN_M`)
            g_concrete.push_sloped_slab(
                st.entrance_pt(0.0, 0.0, h_drop),
                st.entrance_pt(UPPER_RUN_M, 0.0, mid_y_rel),
                right,
                stair_hw,
                0.28,
                2.0,
                Some(&mut col_data),
            );
            // Center brushed-steel divider handrail on the wide Raffles City grand staircase
            if is_raffles {
                let h0 = st.entrance_pt(0.4, 0.0, h_drop + 1.0);
                let h1 = st.entrance_pt(UPPER_RUN_M - 0.2, 0.0, mid_y_rel + 1.0);
                let hd = (h1 - h0).normalize_or_zero();
                g_steel.push_box(
                    (h0 + h1) * 0.5,
                    hd,
                    right,
                    up,
                    (h1 - h0).length() * 0.5,
                    0.045,
                    0.045,
                    1.0,
                    None,
                );
                for &pa in &[0.6f32, 5.5, 10.5, UPPER_RUN_M - 0.4] {
                    let t = pa / UPPER_RUN_M;
                    let py_rel = h_drop + (mid_y_rel - h_drop) * t;
                    g_steel.push_box(
                        st.entrance_pt(pa, 0.0, py_rel + 0.5),
                        fwd,
                        right,
                        up,
                        0.045,
                        0.045,
                        0.5,
                        1.0,
                        None,
                    );
                }
            }

            // Mid-Level Concourse Landing (`UPPER_RUN_M -> UPPER_RUN_M + MID_LANDING_M`)
            let mid_a0 = UPPER_RUN_M;
            let mid_a1 = UPPER_RUN_M + MID_LANDING_M;
            g_concrete.push_box(
                st.entrance_pt((mid_a0 + mid_a1) * 0.5, 0.0, mid_y_rel - 0.16),
                fwd,
                right,
                up,
                MID_LANDING_M * 0.5 + 0.1,
                stair_hw + 0.08,
                0.16,
                2.0,
                Some(&mut col_data),
            );
            station_lights.push((
                st.entrance_pt((mid_a0 + mid_a1) * 0.5, 0.0, mid_y_rel + 2.9),
                [0.42, 0.68, 0.92, 1.3],
                11.0,
            ));

            // Lower Flight: continues STRAIGHT FORWARD (`mid_a1 -> STAIR_END_ALONG = 35.0 m`)
            let n_lower = if is_raffles { 36usize } else { 45usize };
            let lower_step_run = LOWER_RUN_M / n_lower as f32;
            let lower_step_rise = mid_y_rel / n_lower as f32;
            for k in 0..n_lower {
                let a = mid_a1 + (k as f32 + 0.5) * lower_step_run;
                let top = mid_y_rel - (k as f32 + 1.0) * lower_step_rise;
                g_concrete.push_box(
                    st.entrance_pt(a, 0.0, top - lower_step_rise * 0.55),
                    fwd,
                    right,
                    up,
                    lower_step_run * 0.55,
                    stair_hw,
                    lower_step_rise * 0.55,
                    1.0,
                    None,
                );
                if k == 0 || k + 1 == n_lower || k % 5 == 0 {
                    g_yellow.push_box(
                        st.entrance_pt(a - lower_step_run * 0.42, 0.0, top + 0.008),
                        fwd,
                        right,
                        up,
                        0.045,
                        stair_hw - 0.06,
                        0.008,
                        1.0,
                        None,
                    );
                }
            }
            // Smooth continuous ramp collider for Lower Flight (`mid_a1 -> STAIR_END_ALONG`)
            g_concrete.push_sloped_slab(
                st.entrance_pt(mid_a1, 0.0, mid_y_rel),
                st.entrance_pt(STAIR_END_ALONG, 0.0, 0.0),
                right,
                stair_hw,
                0.28,
                2.0,
                Some(&mut col_data),
            );

            // Sloped side walls + sloped enclosed ceiling along the entire 35 m straight stair shaft
            // (`3.8 m` vertical headroom at every point; underground ceiling starts past `WELL_LEN`!)
            let stair_y_at = |a: f32| -> f32 {
                if a <= UPPER_RUN_M {
                    h_drop - (a / UPPER_RUN_M) * (h_drop - mid_y_rel)
                } else if a <= mid_a1 {
                    mid_y_rel
                } else {
                    mid_y_rel * (1.0 - ((a - mid_a1) / LOWER_RUN_M).clamp(0.0, 1.0))
                }
            };
            let shaft_segs = 10usize;
            for k in 0..shaft_segs {
                let a0 = (k as f32 / shaft_segs as f32) * STAIR_END_ALONG;
                let a1 = ((k + 1) as f32 / shaft_segs as f32) * STAIR_END_ALONG;
                let y0 = stair_y_at(a0);
                let y1 = stair_y_at(a1);
                let top0 = (y0 + 3.85).min(h_drop);
                let top1 = (y1 + 3.85).min(h_drop);
                // Left & right tiled stairwell walls (solid collider so player stays inside shaft)
                for side in [-1.0f32, 1.0] {
                    let lat = side * (well_hw + 0.06);
                    let p00 = st.entrance_pt(a0, lat, y0 - 0.3);
                    let p10 = st.entrance_pt(a1, lat, y1 - 0.3);
                    let p11 = st.entrance_pt(a1, lat, top1);
                    let p01 = st.entrance_pt(a0, lat, top0);
                    if side > 0.0 {
                        g_tile.push_quad(p00, p01, p11, p10, 2.5, Some(&mut col_data));
                    } else {
                        g_tile.push_quad(p00, p10, p11, p01, 2.5, Some(&mut col_data));
                    }
                    // Handrail / accent stripe (crimson Line 1 on MTR stations, brushed steel at Raffles City)
                    let h0 = st.entrance_pt(a0, side * (well_hw - 0.04), y0 + 1.1);
                    let h1 = st.entrance_pt(a1, side * (well_hw - 0.04), y1 + 1.1);
                    let sdir = (h1 - h0).normalize_or_zero();
                    let slen = (h1 - h0).length();
                    let rail_geom = if is_raffles { &mut g_steel } else { &mut g_red };
                    rail_geom.push_box(
                        (h0 + h1) * 0.5,
                        sdir,
                        right,
                        up,
                        slen * 0.51,
                        0.04,
                        0.08,
                        2.0,
                        None,
                    );
                }
                // Enclosed concrete ceiling + fluorescent tube over the underground portion (`a0 >= well_len - 1.0`)
                if a0 >= well_len - 1.0 {
                    g_concrete.push_sloped_slab(
                        st.entrance_pt(a0, 0.0, top0 + 0.2),
                        st.entrance_pt(a1, 0.0, top1 + 0.2),
                        right,
                        well_hw + 0.15,
                        0.22,
                        3.0,
                        None,
                    );
                    let f0 = st.entrance_pt(a0, 0.0, top0 - 0.08);
                    let f1 = st.entrance_pt(a1, 0.0, top1 - 0.08);
                    let fdir = (f1 - f0).normalize_or_zero();
                    g_fluor.push_box(
                        (f0 + f1) * 0.5,
                        fdir,
                        right,
                        up,
                        (f1 - f0).length() * 0.44,
                        0.12,
                        0.04,
                        2.0,
                        None,
                    );
                }
            }
            // Extra stairwell lights halfway down Upper & Lower flights
            station_lights.push((
                st.entrance_pt(8.0, 0.0, stair_y_at(8.0) + 2.8),
                [1.0, 0.78, 0.48, 1.45],
                10.0,
            ));
            station_lights.push((
                st.entrance_pt(27.0, 0.0, stair_y_at(27.0) + 2.8),
                [0.42, 0.68, 0.92, 1.15],
                10.0,
            ));
        }

        // 3. Build Twin Rails, Sleepers, and Enclosed Subway Tunnels along Line 1
        let total_len = spine.total_len();
        let seg_len = 6.0f32;
        let mut s = 0.0f32;
        while s < total_len {
            let s_next = (s + seg_len).min(total_len);
            let s_mid = (s + s_next) * 0.5;
            let ds = s_next - s;
            let in_station = stations
                .iter()
                .any(|st| (s_mid - st.spine_s).abs() <= PLATFORM_HALF_LEN + 0.8);

            for &lat in &[-TRACK_LAT_M, TRACK_LAT_M] {
                let (p_mid, fwd, right) = spine.sample(s_mid, lat);
                let up = Vec3::Y;

                for r_side in [-0.72f32, 0.72] {
                    g_rail.push_box(
                        p_mid + right * r_side + up * 0.10,
                        fwd,
                        right,
                        up,
                        ds * 0.51,
                        0.045,
                        0.09,
                        2.0,
                        None,
                    );
                }
                let n_sleepers = ((ds / 1.5).round() as usize).max(1);
                for k in 0..n_sleepers {
                    let ss = s + (k as f32 + 0.5) * (ds / n_sleepers as f32);
                    let (ps, fs, rs) = spine.sample(ss, lat);
                    g_grime.push_box(ps + up * 0.03, fs, rs, up, 0.12, 1.15, 0.04, 1.0, None);
                }

                if !in_station {
                    let bore_hw = 2.25f32;
                    let bore_h = 4.65f32;
                    g_grime.push_box(
                        p_mid - up * 0.18,
                        fwd,
                        right,
                        up,
                        ds * 0.5 + 3.0,
                        bore_hw + 0.2,
                        0.18,
                        3.0,
                        Some(&mut col_data),
                    );
                    for w_side in [-1.0f32, 1.0] {
                        g_grime.push_box(
                            p_mid + right * (w_side * bore_hw) + up * (bore_h * 0.5),
                            fwd,
                            right,
                            up,
                            ds * 0.5 + 3.0,
                            0.30,
                            bore_h * 0.5 + 0.2,
                            3.0,
                            Some(&mut col_data),
                        );
                    }
                    g_concrete.push_box(
                        p_mid + up * (bore_h + 0.18),
                        fwd,
                        right,
                        up,
                        ds * 0.5 + 3.0,
                        bore_hw + 0.4,
                        0.22,
                        3.0,
                        None,
                    );
                    if ((s_mid / 24.0).floor() as i32)
                        != (((s_mid - seg_len) / 24.0).floor() as i32)
                    {
                        g_fluor.push_box(
                            p_mid + right * (-lat.signum() * (bore_hw - 0.24)) + up * 2.85,
                            fwd,
                            right,
                            up,
                            0.75,
                            0.05,
                            0.08,
                            1.0,
                            None,
                        );
                    }
                }
            }
            s = s_next;
        }

        let mut static_batches = Vec::new();
        let mut push_batch = |gb: GeoBuilder, label: &str, mat: usize, tint: Vec3, shadow: bool| {
            if let Some(mesh_id) = gb.upload(renderer, label) {
                static_batches.push(StaticBatch {
                    mesh_id,
                    material_id: mat,
                    tint,
                    cast_shadow: shadow,
                });
            }
        };
        push_batch(
            g_concrete,
            "subway_concrete",
            mat_concrete,
            Vec3::ONE,
            false,
        );
        push_batch(g_grime, "subway_grime", mat_grime, Vec3::ONE, false);
        push_batch(g_tile, "subway_tile", mat_tile, Vec3::ONE, false);
        push_batch(
            g_yellow,
            "subway_yellow",
            mat_yellow_tactile,
            Vec3::ONE,
            false,
        );
        push_batch(g_red, "subway_red", mat_line1_red, Vec3::ONE, false);
        push_batch(g_steel, "subway_steel", mat_dark_steel, Vec3::ONE, false);
        push_batch(g_rail, "subway_rail", mat_rail_steel, Vec3::ONE, false);
        push_batch(g_glass, "subway_glass", mat_glass, Vec3::ONE, false);
        push_batch(
            g_fluor,
            "subway_fluor",
            mat_fluorescent,
            Vec3::new(1.05, 0.82, 0.50),
            false,
        );
        push_batch(
            g_led,
            "subway_led",
            mat_led_blue,
            Vec3::new(0.28, 0.72, 1.15),
            false,
        );
        push_batch(
            g_pearl,
            "raffles_entrance_pearl",
            mat_pearl,
            Vec3::ONE,
            true,
        );
        push_batch(g_aqua, "raffles_entrance_glass", mat_aqua, Vec3::ONE, false);
        push_batch(
            g_cyan,
            "raffles_entrance_cyan",
            mat_cyan,
            Vec3::new(0.38, 0.82, 1.08),
            false,
        );

        let n_tris = col_data.1.len();
        if !col_data.1.is_empty() {
            physics.add_static_trimesh(
                col_data.0,
                col_data.1,
                ColliderTag {
                    kind: ColliderKind::StaticWorld,
                    id: 0,
                    material: engine_core::MaterialKind::Concrete,
                },
            );
        }

        let lead_path = crate::runtime_paths::asset_path("assets/vehicles/subway/lead_car.glb");
        let mid_path = crate::runtime_paths::asset_path("assets/vehicles/subway/mid_car.glb");
        let lead_car = load_and_upload_model(renderer, &lead_path, "subway_lead_car");
        let mid_car = load_and_upload_model(renderer, &mid_path, "subway_mid_car");

        println!(
            "[subway-line1] built 4 stations (较场口/解放碑/小什字/朝天门) len={:.0}m collider_tris={} lead={} mid={}",
            total_len,
            n_tris,
            lead_car.is_some(),
            mid_car.is_some(),
        );
        for st in &stations {
            println!(
                "  [subway-line1] stop {} {} ({}) surface_y={:.1}m platform_y={:.1}m entrance=({:.0},{:.0}) platform=({:.0},{:.0})",
                st.spec.index,
                st.spec.zh,
                st.spec.en,
                st.surface_y,
                st.platform_y,
                st.spec.entrance_xz[0],
                st.spec.entrance_xz[1],
                st.platform_center_xz.x,
                st.platform_center_xz.y,
            );
        }

        // Start Eastbound train approaching 解放碑 (station 1) and Westbound train approaching 小什字 (station 2)
        let trains = [
            SubwayTrain::new(1, (stations[1].spine_s - 45.0).max(10.0), 1),
            SubwayTrain::new(-1, (stations[2].spine_s + 55.0).min(total_len - 10.0), 2),
        ];

        Self {
            stations,
            spine,
            static_batches,
            station_lights,
            lead_car,
            mid_car,
            trains,
            riding_train: None,
            waiting_station: None,
            platform_wait_timer: 0.0,
        }
    }

    /// Returns the station index if the player is standing on (or beside) that underground platform.
    pub fn player_platform_station(&self, player_pos: Vec3) -> Option<usize> {
        for st in &self.stations {
            let dy = (player_pos.y - st.platform_y).abs();
            if dy > 4.0 {
                continue;
            }
            let rel = Vec2::new(
                player_pos.x - st.platform_center_xz.x,
                player_pos.z - st.platform_center_xz.y,
            );
            let along = rel.dot(st.fwd_xz);
            let lat = rel.dot(st.right_xz);
            if along.abs() <= PLATFORM_HALF_LEN + 2.5 && lat.abs() <= OUTER_WALL_LAT_M + 1.0 {
                return Some(st.spec.index);
            }
        }
        None
    }

    /// Checks whether `player_pos` is inside the horizontal footprint of a
    /// stopped train car (or stepping across the platform-to-car gap) and
    /// returns the solid interior car-floor Y so the player never falls onto the tracks.
    fn stopped_car_floor_y(&self, player_pos: Vec3) -> Option<f32> {
        for train in &self.trains {
            if !matches!(train.phase, TrainPhase::Boarding { .. }) {
                continue;
            }
            let (tpos, fwd, right) = self.spine.sample(train.s, train.track_lat());
            let floor_y = tpos.y + TRAIN_FLOOR_ABOVE_TRACK_M;
            if (player_pos.y - floor_y).abs() > 1.8 {
                continue;
            }
            let rel = player_pos - tpos;
            let along = rel.dot(Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero());
            let lat = rel.dot(right);
            // Full 3-car train length is 40.5 m (half = 20.25 m), width 2.8 m (+ 0.45 m platform gap bridge)
            if along.abs() <= 20.5 && lat.abs() <= 1.85 {
                return Some(floor_y);
            }
        }
        None
    }

    /// Advances both Line 1 trains, enforces the 60-second arrival cadence when
    /// the player waits on a platform, supports walking on stopped train car floors,
    /// updates player position while riding, and forces disembark at terminal stations.
    pub fn step(&mut self, dt: f32, player_pos: Vec3) -> SubwayStepOutcome {
        let mut out = SubwayStepOutcome::default();
        let dt = dt.clamp(0.0, 0.1);
        let total_len = self.spine.total_len();

        // 1. Track platform waiting & 60-second arrival cadence
        let on_platform = if self.riding_train.is_none() {
            self.player_platform_station(player_pos)
        } else {
            None
        };
        if let Some(st_idx) = on_platform {
            if self.waiting_station != Some(st_idx) {
                self.waiting_station = Some(st_idx);
                // First arrival on a platform: bring a train in within ~10 s,
                // then repeat on the 60-second schedule thereafter.
                self.platform_wait_timer = PLATFORM_CADENCE_SECONDS - 10.0;
            } else {
                self.platform_wait_timer += dt;
            }
            if self.platform_wait_timer >= PLATFORM_CADENCE_SECONDS {
                self.platform_wait_timer = 0.0;
                let any_here = self.trains.iter().any(
                    |t| matches!(t.phase, TrainPhase::Boarding { station } if station == st_idx),
                );
                if !any_here {
                    let ti = if st_idx < STATION_COUNT - 1 { 0 } else { 1 };
                    let t = &mut self.trains[ti];
                    let target_s = self.stations[st_idx].spine_s;
                    let approach_dist = 72.0;
                    t.s = (target_s - t.dir as f32 * approach_dist).clamp(5.0, total_len - 5.0);
                    t.speed = TRAIN_CRUISE_SPEED * 0.85;
                    t.phase = TrainPhase::Running;
                    t.next_station = st_idx;
                }
            }
        } else {
            self.waiting_station = None;
            self.platform_wait_timer = 0.0;
        }

        // 2. Step each train along Line 1
        for (ti, train) in self.trains.iter_mut().enumerate() {
            match train.phase {
                TrainPhase::Boarding { station } => {
                    train.speed = 0.0;
                    train.dwell_timer -= dt;
                    if train.dwell_timer <= 0.0 {
                        if train.is_terminal_station(station) {
                            if train.dir > 0 {
                                train.s = 6.0;
                                train.next_station = 0;
                            } else {
                                train.s = total_len - 6.0;
                                train.next_station = STATION_COUNT - 1;
                            }
                            train.speed = TRAIN_CRUISE_SPEED * 0.5;
                            train.phase = TrainPhase::Running;
                        } else {
                            train.next_station = (station as i32 + train.dir) as usize;
                            train.phase = TrainPhase::Running;
                        }
                    }
                }
                TrainPhase::Running => {
                    let target_s = self.stations[train.next_station].spine_s;
                    let dist_to_stop = (target_s - train.s) * train.dir as f32;
                    let brake_dist = (train.speed * train.speed) / (2.0 * TRAIN_ACCEL) + 4.0;
                    if dist_to_stop <= 0.6 {
                        train.s = target_s;
                        train.speed = 0.0;
                        train.phase = TrainPhase::Boarding {
                            station: train.next_station,
                        };
                        train.dwell_timer = DWELL_SECONDS;

                        // Force player onto the platform at terminal stations!
                        if self.riding_train == Some(ti)
                            && train.is_terminal_station(train.next_station)
                        {
                            self.riding_train = None;
                            let st = &self.stations[train.next_station];
                            out.forced_exit_pos = Some(st.platform_pt(0.0, 0.0, 0.12));
                            out.toast = Some(format!(
                                "Line 1 Terminus: {} ({}) — exited to platform",
                                st.spec.zh, st.spec.en
                            ));
                        }
                    } else if dist_to_stop <= brake_dist {
                        train.speed = (train.speed - TRAIN_ACCEL * dt).max(1.8);
                    } else {
                        train.speed = (train.speed + TRAIN_ACCEL * dt).min(TRAIN_CRUISE_SPEED);
                    }
                    train.s =
                        (train.s + train.dir as f32 * train.speed * dt).clamp(2.0, total_len - 2.0);
                }
            }
        }

        // 3. Support walking on stopped train car floors (never fall onto tracks!)
        if self.riding_train.is_none() {
            out.car_floor_support_y = self.stopped_car_floor_y(player_pos);
        }

        // 4. Update riding player position & HUD prompts
        if let Some(ti) = self.riding_train {
            let train = &self.trains[ti];
            let (pos, _, _) = self.spine.sample(train.s, train.track_lat());
            out.ride_player_pos = Some(pos + Vec3::Y * TRAIN_FLOOR_ABOVE_TRACK_M);
            out.prompt = Some(match train.phase {
                TrainPhase::Boarding { station } => {
                    let st = &self.stations[station];
                    format!(
                        "[E] Exit Line 1 at {} ({})  |  Bound for {} ({:.0}s)",
                        st.spec.zh,
                        st.spec.en,
                        train.terminus_name(),
                        train.dwell_timer.ceil().max(1.0)
                    )
                }
                TrainPhase::Running => {
                    let next = &self.stations[train.next_station];
                    format!(
                        "Line 1 -> {}  |  Next stop: {} ({})",
                        train.terminus_name(),
                        next.spec.zh,
                        next.spec.en
                    )
                }
            });
        } else if let Some(st_idx) = on_platform {
            let mut board_prompt = None;
            for train in &self.trains {
                if let TrainPhase::Boarding { station } = train.phase
                    && station == st_idx
                    && !train.is_terminal_station(st_idx)
                {
                    let (tpos, _, _) = self.spine.sample(train.s, train.track_lat());
                    if Vec2::new(player_pos.x - tpos.x, player_pos.z - tpos.z).length() <= 28.0 {
                        let next_st = &self.stations[(st_idx as i32 + train.dir) as usize];
                        board_prompt = Some(format!(
                            "[E] Board Line 1 -> {} (Next: {})  |  Departs {:.0}s",
                            train.terminus_name(),
                            next_st.spec.zh,
                            train.dwell_timer.ceil().max(1.0)
                        ));
                        break;
                    }
                }
            }
            if board_prompt.is_some() {
                out.prompt = board_prompt;
            } else {
                let st = &self.stations[st_idx];
                let eta = (PLATFORM_CADENCE_SECONDS - self.platform_wait_timer)
                    .ceil()
                    .max(1.0) as u32;
                out.prompt = Some(format!(
                    "Line 1 — {} ({}) Platform  |  Next train ~{}s",
                    st.spec.zh, st.spec.en, eta
                ));
            }
        }

        out
    }

    /// Handles `E` key press: boards a stopped train on the platform (or inside
    /// a stopped car), or exits a stopped train onto the island platform.
    pub fn try_toggle_ride(&mut self, player_pos: Vec3) -> Option<(Vec3, String)> {
        if let Some(ti) = self.riding_train {
            let train = &self.trains[ti];
            if let TrainPhase::Boarding { station } = train.phase {
                self.riding_train = None;
                let st = &self.stations[station];
                let exit_pos = st.platform_pt(0.0, train.dir as f32 * 1.4, 0.12);
                return Some((
                    exit_pos,
                    format!("Exited Line 1 at {} ({})", st.spec.zh, st.spec.en),
                ));
            }
            return None;
        }

        let st_idx = self.player_platform_station(player_pos)?;
        for (ti, train) in self.trains.iter().enumerate() {
            if let TrainPhase::Boarding { station } = train.phase
                && station == st_idx
                && !train.is_terminal_station(st_idx)
            {
                let (tpos, _, _) = self.spine.sample(train.s, train.track_lat());
                if Vec2::new(player_pos.x - tpos.x, player_pos.z - tpos.z).length() <= 28.0 {
                    self.riding_train = Some(ti);
                    return Some((
                        tpos + Vec3::Y * TRAIN_FLOOR_ABOVE_TRACK_M,
                        format!("Boarded Line 1 -> {}", train.terminus_name()),
                    ));
                }
            }
        }
        None
    }

    pub fn append_draws(&self, out: &mut Vec<DrawCmd>) {
        for b in &self.static_batches {
            out.push(DrawCmd {
                mesh_id: b.mesh_id,
                material_id: b.material_id,
                model: Mat4::IDENTITY,
                tint: b.tint,
                snow_weight: 0.0,
                cast_shadow: b.cast_shadow,
            });
        }

        let car_offsets: [(f32, bool, bool); 3] = [
            (13.4, true, false),
            (0.0, false, false),
            (-13.4, true, true),
        ];
        for train in &self.trains {
            let lat = train.track_lat();
            for &(off_s, is_lead, flip) in &car_offsets {
                let model_opt = if is_lead {
                    self.lead_car.as_ref()
                } else {
                    self.mid_car.as_ref()
                };
                let Some(uploaded) = model_opt else {
                    continue;
                };
                let car_s = train.s + train.dir as f32 * off_s;
                let (pos, fwd, _) = self.spine.sample(car_s, lat);
                let travel_dir = fwd * train.dir as f32;
                let yaw = travel_dir.x.atan2(travel_dir.z) + if flip { PI } else { 0.0 };
                let pitch = (-travel_dir.y).asin() * if flip { -1.0 } else { 1.0 };
                let car_pos = pos + Vec3::Y * (0.18 - uploaded.min_y);
                let xform = Mat4::from_translation(car_pos)
                    * Mat4::from_rotation_y(yaw)
                    * Mat4::from_rotation_x(pitch);
                for batch in &uploaded.batches {
                    out.push(DrawCmd {
                        mesh_id: batch.mesh_id,
                        material_id: batch.material_id,
                        model: xform,
                        tint: batch.tint,
                        snow_weight: 0.0,
                        cast_shadow: false,
                    });
                }
            }
        }
    }

    pub fn append_lights(&self, cam_pos: Vec3, lights: &mut Vec<LocalLightGpu>) {
        let r2 = 75.0 * 75.0;
        for &(pos, color_int, radius) in &self.station_lights {
            if pos.distance_squared(cam_pos) <= r2 {
                lights.push(LocalLightGpu {
                    pos_radius: [pos.x, pos.y, pos.z, radius],
                    color_int,
                });
            }
        }
        for train in &self.trains {
            let (head_pos, fwd, _) = self
                .spine
                .sample(train.s + train.dir as f32 * 21.0, train.track_lat());
            if head_pos.distance_squared(cam_pos) <= 95.0 * 95.0 {
                let lamp = head_pos + Vec3::Y * 1.4 + fwd * (train.dir as f32 * 1.5);
                lights.push(LocalLightGpu {
                    pos_radius: [lamp.x, lamp.y, lamp.z, 22.0],
                    color_int: [1.0, 0.88, 0.68, 2.4],
                });
            }
            let (mid_pos, _, _) = self.spine.sample(train.s, train.track_lat());
            if mid_pos.distance_squared(cam_pos) <= 75.0 * 75.0 {
                lights.push(LocalLightGpu {
                    pos_radius: [mid_pos.x, mid_pos.y + 2.4, mid_pos.z, 11.0],
                    color_int: [1.0, 0.84, 0.60, 1.15],
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;
