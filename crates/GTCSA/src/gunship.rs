//! v0.2.14 GTA-mode gunship drone.
//!
//! `U` lifts a drone camera 50-100 m above the street, under a point 30-60 m
//! ahead of the player, and aims it down the block. The player body is left
//! standing where it was: the drone owns mouse look, movement input is
//! suspended and the regular third-person camera blends out and back in.
//!
//! The module is rules-only and deterministic: the host owns the renderer, the
//! physics ray casts that place the camera and the actual round spawn. That is
//! what keeps the weapon table, the settle gate, the cooldown ladder and the
//! reticle validity testable without a GPU.

use engine_physics::HybridPhysicsWorld;
use engine_render::{Hud2d, UiLayout};
use glam::{Mat4, Vec3};

/// Horizontal offset from the player to the point the drone hangs over.
pub const DRONE_AHEAD_M: f32 = 45.0;
/// Drone altitude above the ground below that point. A lower street-level
/// orbit keeps the reticle on facade details and makes blast scale readable.
pub const DRONE_ALTITUDE_M: f32 = 32.0;
/// First-person-entry blend duration.
pub const DRONE_ENTER_SECS: f32 = 0.55;
/// Exit blend duration.
pub const DRONE_EXIT_SECS: f32 = 0.40;
/// Initial look-down pitch (~ -60 deg), framed at the street ahead.
pub const DRONE_ENTRY_PITCH: f32 = -1.05;
/// Pitch window: the camera always looks at the ground, never at the horizon
/// or straight down.
pub const DRONE_MIN_PITCH: f32 = -1.35;
pub const DRONE_MAX_PITCH: f32 = -0.22;
/// Slower yaw response gives the drone a deliberate, gradual sweep.
pub const DRONE_LOOK_SENSITIVITY: f32 = 0.0012;
/// Aim movement smaller than this (radians) does not reset the settle gate.
pub const DRONE_SETTLE_DEADBAND: f32 = 0.0012;

/// One of the four gunship weapons, in ascending calibre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GunshipWeapon {
    /// 7.62x51: near-continuous rifle cadence, chips and carves.
    Rifle762,
    /// 20 mm M61: short burst cadence, opens facade/shop/podium holes.
    Cannon20,
    /// 40 mm Bofors: ~1 s between rounds.
    Bofors40,
    /// 105 mm howitzer: several seconds between rounds, breaches walls.
    Howitzer105,
}

impl GunshipWeapon {
    pub const ALL: [Self; 4] = [
        Self::Rifle762,
        Self::Cannon20,
        Self::Bofors40,
        Self::Howitzer105,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::Rifle762 => 0,
            Self::Cannon20 => 1,
            Self::Bofors40 => 2,
            Self::Howitzer105 => 3,
        }
    }

    /// The key the HUD prints. A and H are the brief's fixed keys; the drone
    /// suspends WASD movement, so S and D have no live gameplay conflict.
    pub const fn key_label(self) -> &'static str {
        match self {
            Self::Rifle762 => "A",
            Self::Cannon20 => "S",
            Self::Bofors40 => "D",
            Self::Howitzer105 => "H",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rifle762 => "7.62 MM",
            Self::Cannon20 => "20 MM M61",
            Self::Bofors40 => "40 MM BOFORS",
            Self::Howitzer105 => "105 MM",
        }
    }

    /// Seconds between rounds. Grows monotonically with calibre.
    pub const fn cooldown_secs(self) -> f32 {
        match self {
            Self::Rifle762 => 0.085,
            Self::Cannon20 => 0.22,
            Self::Bofors40 => 1.0,
            Self::Howitzer105 => 4.5,
        }
    }

    /// Seconds the reticle needs after the aim moves or the weapon changes.
    /// Small arms settle instantly; a 105 mm needs half a second.
    pub const fn settle_secs(self) -> f32 {
        match self {
            Self::Rifle762 => 0.0,
            Self::Cannon20 => 0.20,
            Self::Bofors40 => 0.35,
            Self::Howitzer105 => 0.50,
        }
    }

    /// Demolition carve radius handed to the live batch path.
    pub const fn carve_radius(self) -> f32 {
        match self {
            Self::Rifle762 => 0.065,
            Self::Cannon20 => 1.00,
            Self::Bofors40 => 1.80,
            Self::Howitzer105 => 3.25,
        }
    }

    /// Structural damage per direct round. Heavy rounds now breach larger
    /// facade areas instead of leaving a pinhole at the impact point.
    pub const fn struct_damage(self) -> f32 {
        match self {
            Self::Rifle762 => 18.0,
            Self::Cannon20 => 160.0,
            Self::Bofors40 => 190.0,
            Self::Howitzer105 => 1400.0,
        }
    }

    pub const fn pen_energy(self) -> f32 {
        match self {
            Self::Rifle762 => 2.6,
            Self::Cannon20 => 4.0,
            Self::Bofors40 => 5.0,
            Self::Howitzer105 => 8.0,
        }
    }

    /// Travel speed of the spawned round. 7.62 reuses the AK-47 tracer speed so
    /// the rifle impact path is byte-for-byte the existing one.
    pub const fn muzzle_speed(self) -> f32 {
        match self {
            Self::Rifle762 => 170.0,
            Self::Cannon20 => 700.0,
            Self::Bofors40 => 760.0,
            Self::Howitzer105 => 820.0,
        }
    }

    /// Blast radius and actor/vehicle damage for 20 mm and up; `None` means the
    /// 7.62 round only chips and carves.
    pub const fn blast(self) -> Option<(f32, f32)> {
        match self {
            Self::Rifle762 => None,
            Self::Cannon20 => Some((3.0, 95.0)),
            Self::Bofors40 => Some((5.5, 240.0)),
            Self::Howitzer105 => Some((9.0, 760.0)),
        }
    }

    /// Structural part of the radial blast, distinct from actor damage.
    pub const fn blast_struct_damage(self) -> f32 {
        match self {
            Self::Rifle762 => 0.0,
            Self::Cannon20 => 90.0,
            Self::Bofors40 => 180.0,
            Self::Howitzer105 => 900.0,
        }
    }

    /// Volumetric smoke plume lifetime at the impact, seconds.
    pub const fn smoke_secs(self) -> f32 {
        match self {
            Self::Rifle762 => 0.0,
            Self::Cannon20 => 4.5,
            Self::Bofors40 => 6.0,
            Self::Howitzer105 => 12.0,
        }
    }

    /// Tracer thickness multiplier for the larger rounds.
    pub const fn tracer_scale(self) -> f32 {
        match self {
            Self::Rifle762 => 1.0,
            Self::Cannon20 => 2.4,
            Self::Bofors40 => 3.8,
            Self::Howitzer105 => 6.0,
        }
    }
}

/// Drone camera plus the per-weapon fire state.
#[derive(Clone, Debug)]
pub struct GunshipState {
    active: bool,
    /// 0 = normal camera, 1 = full drone camera.
    blend: f32,
    yaw: f32,
    pitch: f32,
    /// Player yaw at entry, fixing the "ahead of the player" anchor.
    anchor_yaw: f32,
    camera: Vec3,
    ground_y: f32,
    aim_point: Option<Vec3>,
    selected: GunshipWeapon,
    cooldowns: [f32; 4],
    settle: f32,
    aim_dirty: bool,
    /// Last shot's aim point and remaining marker lifetime.
    marker: Option<(Vec3, f32)>,
}

impl Default for GunshipState {
    fn default() -> Self {
        Self::new()
    }
}

impl GunshipState {
    pub fn new() -> Self {
        Self {
            active: false,
            blend: 0.0,
            yaw: 0.0,
            pitch: DRONE_ENTRY_PITCH,
            anchor_yaw: 0.0,
            camera: Vec3::ZERO,
            ground_y: 0.0,
            aim_point: None,
            selected: GunshipWeapon::Rifle762,
            cooldowns: [0.0; 4],
            settle: 0.0,
            aim_dirty: false,
            marker: None,
        }
    }

    /// True while the drone owns the camera or is blending back.
    pub fn engaged(&self) -> bool {
        self.active || self.blend > 0.0
    }

    pub fn active(&self) -> bool {
        self.active
    }

    #[cfg(test)]
    pub fn blend(&self) -> f32 {
        self.blend
    }

    /// Smoothed 0..1 blend used by the camera lerp.
    pub fn blend_smooth(&self) -> f32 {
        let t = self.blend.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    pub fn selected(&self) -> GunshipWeapon {
        self.selected
    }

    pub fn camera(&self) -> Vec3 {
        self.camera
    }

    pub fn aim_point(&self) -> Option<Vec3> {
        self.aim_point
    }

    /// Look direction from the drone yaw/pitch, in the game's -Z forward frame.
    pub fn forward(&self) -> Vec3 {
        direction_from(self.yaw, self.pitch)
    }

    #[cfg(test)]
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// Toggle the drone. Entry seeds the look from the player's current yaw and
    /// resets the settle gate for the selected weapon.
    pub fn toggle(&mut self, player_pos: Vec3, player_yaw: f32) {
        if self.active {
            self.active = false;
            self.aim_point = None;
            return;
        }
        self.active = true;
        self.yaw = player_yaw;
        self.pitch = DRONE_ENTRY_PITCH;
        self.anchor_yaw = player_yaw;
        self.aim_dirty = true;
        self.settle = self.selected.settle_secs();
        self.camera = Vec3::new(player_pos.x, player_pos.y + DRONE_ALTITUDE_M, player_pos.z);
        self.ground_y = player_pos.y;
    }

    /// Force the drone down (mode change, death, entering a vehicle).
    pub fn disengage(&mut self) {
        self.active = false;
        self.aim_point = None;
    }

    /// Select a weapon and arm its settle gate. Re-selecting the current weapon
    /// is a no-op so holding the fire key does not re-settle every round.
    pub fn select(&mut self, weapon: GunshipWeapon) {
        if self.selected != weapon {
            self.selected = weapon;
            self.aim_dirty = true;
            self.settle = weapon.settle_secs();
        }
    }

    /// Mouse look. Aim movement is tracked so a big calibre has to settle.
    pub fn apply_look(&mut self, dx: f32, dy: f32, sens: f32) {
        if !self.active {
            return;
        }
        let new_yaw = self.yaw - dx * sens;
        let new_pitch = (self.pitch - dy * sens).clamp(DRONE_MIN_PITCH, DRONE_MAX_PITCH);
        if (new_yaw - self.yaw).abs() > DRONE_SETTLE_DEADBAND
            || (new_pitch - self.pitch).abs() > DRONE_SETTLE_DEADBAND
        {
            self.aim_dirty = true;
        }
        self.yaw = new_yaw;
        self.pitch = new_pitch;
    }

    /// Fixed-step update: blend, anchor, camera, ray-cast aim, settle/cooldown.
    pub fn step(
        &mut self,
        dt: f32,
        physics: &HybridPhysicsWorld,
        player_pos: Vec3,
        player_hp: f32,
        gta_mode: bool,
    ) {
        if !gta_mode || player_hp <= 0.0 {
            self.active = false;
        }
        if self.active {
            self.blend = (self.blend + dt / DRONE_ENTER_SECS).min(1.0);
        } else {
            self.blend = (self.blend - dt / DRONE_EXIT_SECS).max(0.0);
        }

        for cooldown in &mut self.cooldowns {
            *cooldown = (*cooldown - dt).max(0.0);
        }
        if let Some((_, ttl)) = &mut self.marker {
            *ttl = (*ttl - dt).max(0.0);
        }
        if self.marker.is_some_and(|(_, ttl)| ttl <= 0.0) {
            self.marker = None;
        }

        if self.blend <= 0.0 && !self.active {
            self.aim_point = None;
            return;
        }

        // Anchor: a point DRONE_AHEAD_M ahead of the standing body, at the
        // player's entry yaw. Ray-cast the street below it; a miss keeps the
        // player's own floor height so the camera never jumps to y=0.
        let ahead = Vec3::new(-self.anchor_yaw.sin(), 0.0, -self.anchor_yaw.cos());
        let anchor = player_pos + ahead * DRONE_AHEAD_M;
        self.ground_y = ground_below(physics, anchor.x, anchor.z).unwrap_or(player_pos.y);
        self.camera = Vec3::new(anchor.x, self.ground_y + DRONE_ALTITUDE_M, anchor.z);

        self.aim_point = cast_aim(physics, self.camera, self.forward(), self.ground_y);

        if self.aim_dirty {
            self.settle = self.selected.settle_secs();
            self.aim_dirty = false;
        } else {
            self.settle = (self.settle - dt).max(0.0);
        }
    }

    pub fn cooldown_remaining(&self) -> f32 {
        self.cooldowns[self.selected.index()]
    }

    /// Per-weapon cooldown, 0 = ready and 1 = just fired, so the rack shows
    /// every calibre, not only the selected one.
    pub fn cooldown_ratio_for(&self, weapon: GunshipWeapon) -> f32 {
        (self.cooldowns[weapon.index()] / weapon.cooldown_secs()).clamp(0.0, 1.0)
    }

    pub fn settle_remaining(&self) -> f32 {
        self.settle
    }

    /// The reticle is valid only once the drone is up, the aim ray has a hit,
    /// the weapon has settled and the cooldown has elapsed.
    pub fn reticle_valid(&self) -> bool {
        self.active
            && self.blend >= 0.55
            && self.aim_point.is_some()
            && self.settle <= 0.0
            && self.cooldown_remaining() <= 0.0
    }

    /// True when a trigger pull would produce a round this step.
    pub fn can_fire(&self) -> bool {
        self.reticle_valid()
    }

    /// Consume the shot: start the cooldown and pin an impact marker.
    pub fn begin_fire(&mut self) -> Option<Vec3> {
        if !self.can_fire() {
            return None;
        }
        let point = self.aim_point?;
        self.cooldowns[self.selected.index()] = self.selected.cooldown_secs();
        self.marker = Some((point, 0.45));
        Some(point)
    }

    /// World-space marker of the last shot, while it is still visible.
    pub fn impact_marker(&self) -> Option<(Vec3, f32)> {
        self.marker
    }

    /// Altitude above the ground under the camera, for the HUD read-out.
    pub fn altitude(&self) -> f32 {
        (self.camera.y - self.ground_y).max(0.0)
    }
}

/// Aim direction from yaw/pitch in the renderer's right-handed frame.
pub fn direction_from(yaw: f32, pitch: f32) -> Vec3 {
    Vec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    )
    .normalize_or_zero()
}

/// Ground height under an XZ point. The ray starts above the tallest CQ ridge
/// tower and is deliberately one-way down.
fn ground_below(physics: &HybridPhysicsWorld, x: f32, z: f32) -> Option<f32> {
    engine_physics::cast_ray_world(physics, Vec3::new(x, 480.0, z), Vec3::NEG_Y, 600.0)
        .map(|hit| hit.pos.y)
}

/// Ray-cast the reticle into the world. If the ray misses (a hole in the mesh,
/// or aiming past the slice edge), fall back to the ground plane so the marker
/// still shows where a round would land.
fn cast_aim(physics: &HybridPhysicsWorld, camera: Vec3, dir: Vec3, ground_y: f32) -> Option<Vec3> {
    if let Some(hit) = engine_physics::cast_ray(physics, camera, dir, 900.0, true) {
        return Some(hit.pos);
    }
    if dir.y < -0.001 {
        let t = (camera.y - ground_y) / -dir.y;
        if t.is_finite() && t > 0.0 && t < 900.0 {
            return Some(camera + dir * t);
        }
    }
    None
}

/// Whether the drone should own mouse look and suspend WASD.
pub fn owns_input(engaged: bool, gta_mode: bool) -> bool {
    engaged && gta_mode
}

// ---------------------------------------------------------------------------
// HUD
// ---------------------------------------------------------------------------

/// Draws the gunship overlay: weapon rack with cooldown bars, centre reticle,
/// settle bar and the world-projected impact marker. Called after `build_hud`
/// so the normal combat HUD is already suppressed by `HudExtras::gunship`.
pub fn draw_hud(hud: &mut Hud2d, layout: &UiLayout, state: &GunshipState, view_proj: Mat4) {
    let a = state.blend_smooth().clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    let (w, h) = layout.physical;
    let cx = w * 0.5;
    let cy = h * 0.5;
    let px = |v: f32| layout.px(v);
    let alpha = |base: f32| (base * a).clamp(0.0, 1.0);

    // Weapon rack, bottom-right (the normal weapon panel is suppressed while
    // the drone is up; bottom-left stays free for health/body panels).
    let panel = layout.rect(
        engine_render::UiAnchor::BottomRight,
        -18.0,
        -18.0,
        330.0,
        152.0,
    );
    hud.push_rect(
        panel.x,
        panel.y,
        panel.w,
        panel.h,
        [0.03, 0.05, 0.07, alpha(0.82)],
    );
    hud.push_rect(
        panel.x,
        panel.y,
        panel.w,
        px(2.0),
        [0.35, 0.85, 1.0, alpha(0.9)],
    );
    hud.push_text(
        panel.x + px(12.0),
        panel.y + px(10.0),
        layout.text_em(1.6),
        &format!("GUNSHIP  ALT {:.0}M  UNLIMITED", state.altitude()),
        [0.55, 0.95, 1.0, alpha(1.0)],
    );
    for weapon in GunshipWeapon::ALL {
        let row = weapon.index() as f32;
        let y = panel.y + px(38.0) + row * px(26.0);
        let selected = state.selected() == weapon;
        if selected {
            hud.push_rect(
                panel.x + px(6.0),
                y - px(3.0),
                panel.w - px(12.0),
                px(23.0),
                [0.10, 0.24, 0.30, alpha(0.85)],
            );
        }
        hud.push_text(
            panel.x + px(12.0),
            y,
            layout.text_em(1.7),
            &format!("[{}] {}", weapon.key_label(), weapon.label()),
            if selected {
                [1.0, 0.92, 0.55, alpha(1.0)]
            } else {
                [0.68, 0.76, 0.84, alpha(0.9)]
            },
        );
        // Cooldown track: filled = cooling down.
        let track = engine_render::UiRect {
            x: panel.x + px(190.0),
            y: y + px(3.0),
            w: px(118.0),
            h: px(7.0),
        };
        hud.push_rect(
            track.x,
            track.y,
            track.w,
            track.h,
            [0.12, 0.13, 0.17, alpha(1.0)],
        );
        let fill = state.cooldown_ratio_for(weapon);
        if fill > 0.0 {
            hud.push_rect(
                track.x,
                track.y,
                (track.w * fill).round(),
                track.h,
                [1.0, 0.45, 0.18, alpha(1.0)],
            );
        }
    }

    // Reticle: four brackets plus a centre dot, amber while settling.
    let valid = state.reticle_valid();
    let col = if valid {
        [0.35, 1.0, 0.55, alpha(1.0)]
    } else {
        [1.0, 0.62, 0.22, alpha(0.95)]
    };
    let gap = px(10.0);
    let len = px(12.0);
    let thick = px(2.0);
    hud.push_rect(cx - gap - len, cy - thick * 0.5, len, thick, col);
    hud.push_rect(cx + gap, cy - thick * 0.5, len, thick, col);
    hud.push_rect(cx - thick * 0.5, cy - gap - len, thick, len, col);
    hud.push_rect(cx - thick * 0.5, cy + gap, thick, len, col);
    hud.push_rect(
        cx - px(2.0),
        cy - px(2.0),
        px(4.0),
        px(4.0),
        [1.0, 1.0, 1.0, alpha(0.9)],
    );

    // Settle bar under the reticle.
    if state.settle_remaining() > 0.0 {
        let total = state.selected().settle_secs().max(0.001);
        let progress = 1.0 - (state.settle_remaining() / total).clamp(0.0, 1.0);
        let bar_w = px(110.0);
        let bar_y = cy + px(30.0);
        hud.push_rect(
            cx - bar_w * 0.5,
            bar_y,
            bar_w,
            px(5.0),
            [0.10, 0.10, 0.12, alpha(1.0)],
        );
        hud.push_rect(
            cx - bar_w * 0.5,
            bar_y,
            (bar_w * progress).round(),
            px(5.0),
            [1.0, 0.75, 0.25, alpha(1.0)],
        );
        hud.push_text(
            cx - px(38.0),
            bar_y + px(9.0),
            layout.text_em(1.4),
            "SETTLING",
            [1.0, 0.82, 0.4, alpha(1.0)],
        );
    }

    // World-projected predicted impact marker plus a fading shot marker.
    if let Some(point) = state.aim_point() {
        draw_marker(hud, layout, view_proj, point, 1.6, col, a);
    }
    if let Some((point, ttl)) = state.impact_marker() {
        let fade = (ttl / 0.45).clamp(0.0, 1.0) * a;
        draw_marker(
            hud,
            layout,
            view_proj,
            point,
            2.2,
            [1.0, 0.55, 0.2, fade],
            fade,
        );
    }
}

fn draw_marker(
    hud: &mut Hud2d,
    layout: &UiLayout,
    view_proj: Mat4,
    world: Vec3,
    world_radius: f32,
    color: [f32; 4],
    alpha: f32,
) {
    let clip = view_proj * world.extend(1.0);
    if clip.w <= 0.05 || !clip.w.is_finite() {
        return;
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.x.abs() > 1.2 || ndc.y.abs() > 1.2 {
        return;
    }
    let (w, h) = layout.physical;
    let x = (ndc.x * 0.5 + 0.5) * w;
    let y = (0.5 - ndc.y * 0.5) * h;
    let r = (layout.px(world_radius * 520.0) / clip.w.max(1.0)).clamp(5.0, 46.0);
    let t = (layout.px(2.0) * alpha).max(1.0);
    let c = [color[0], color[1], color[2], color[3] * alpha];
    // Diamond: four corner brackets, readable from 80 m up.
    hud.push_rect(x - r, y - t * 0.5, r * 0.45, t, c);
    hud.push_rect(x + r * 0.55, y - t * 0.5, r * 0.45, t, c);
    hud.push_rect(x - t * 0.5, y - r, t, r * 0.45, c);
    hud.push_rect(x - t * 0.5, y + r * 0.55, t, r * 0.45, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_ladder_grows_with_calibre() {
        let mut previous_cooldown = 0.0;
        let mut previous_settle = -1.0;
        let mut previous_radius = 0.0;
        for weapon in GunshipWeapon::ALL {
            assert!(
                weapon.cooldown_secs() > previous_cooldown,
                "{:?} cooldown does not grow",
                weapon
            );
            assert!(
                weapon.settle_secs() >= previous_settle,
                "{:?} settle does not grow",
                weapon
            );
            assert!(
                weapon.carve_radius() > previous_radius,
                "{:?} carve radius does not grow",
                weapon
            );
            assert!((0.08..=5.0).contains(&weapon.cooldown_secs()));
            previous_cooldown = weapon.cooldown_secs();
            previous_settle = weapon.settle_secs();
            previous_radius = weapon.carve_radius();
        }
        assert!(GunshipWeapon::Rifle762.settle_secs() == 0.0);
        assert!(GunshipWeapon::Howitzer105.settle_secs() <= 0.6);
    }

    #[test]
    fn blast_starts_at_twenty_millimetres() {
        assert!(GunshipWeapon::Rifle762.blast().is_none());
        for weapon in [
            GunshipWeapon::Cannon20,
            GunshipWeapon::Bofors40,
            GunshipWeapon::Howitzer105,
        ] {
            let (radius, damage) = weapon.blast().expect("blast");
            assert!(radius > 1.0 && damage > 0.0, "{weapon:?}");
            assert!(weapon.smoke_secs() > 0.0);
            assert!(weapon.tracer_scale() > 1.0);
        }
    }

    #[test]
    fn heavy_calibres_have_facade_scale_blasts() {
        assert!(GunshipWeapon::Cannon20.carve_radius() >= 1.0);
        assert!(GunshipWeapon::Bofors40.blast().unwrap().0 >= 5.0);
        assert!(GunshipWeapon::Bofors40.struct_damage() < 210.0);
        assert!(GunshipWeapon::Howitzer105.blast().unwrap().0 >= 8.0);
        assert!(GunshipWeapon::Howitzer105.struct_damage() >= 1_000.0);
        assert!(GunshipWeapon::Howitzer105.blast_struct_damage() >= 800.0);
        assert!(DRONE_ALTITUDE_M < 40.0);
        assert!(DRONE_LOOK_SENSITIVITY <= 0.0012);
    }

    #[test]
    fn toggle_enters_at_altitude_ahead_of_the_body_and_exits_cleanly() {
        use engine_physics::HybridPhysicsWorld;
        let physics = HybridPhysicsWorld::new(1.0 / 128.0);
        let mut state = GunshipState::new();
        let player = Vec3::new(10.0, 3.0, -4.0);
        state.toggle(player, 0.0);
        assert!(state.active());
        assert_eq!(state.yaw(), 0.0);
        state.step(1.0 / 128.0, &physics, player, 100.0, true);
        // No floor mesh in the empty world, so the fallback keeps the player's
        // own floor height; the anchor is still 45 m ahead on -Z.
        assert!((state.camera().z - (player.z - DRONE_AHEAD_M)).abs() < 0.01);
        assert!((state.camera().x - player.x).abs() < 0.01);
        assert!((state.altitude() - DRONE_ALTITUDE_M).abs() < 0.01);
        // Fully blend in after the entry window, then toggle back out.
        for _ in 0..80 {
            state.step(1.0 / 128.0, &physics, player, 100.0, true);
        }
        assert!(state.blend() >= 0.999);
        state.toggle(player, 0.0);
        assert!(!state.active());
        for _ in 0..80 {
            state.step(1.0 / 128.0, &physics, player, 100.0, true);
        }
        assert!(!state.engaged());
        assert_eq!(state.blend(), 0.0);
    }

    #[test]
    fn big_calibres_need_to_settle_before_the_reticle_is_valid() {
        let physics = HybridPhysicsWorld::new(1.0 / 128.0);
        let player = Vec3::new(0.0, 0.0, 0.0);
        let mut state = GunshipState::new();
        state.toggle(player, 0.0);
        for _ in 0..80 {
            state.step(1.0 / 128.0, &physics, player, 100.0, true);
        }
        // The empty world has no mesh; the ground-plane fallback still resolves
        // an aim point inside the 900 m ray.
        assert!(state.aim_point().is_some());
        state.select(GunshipWeapon::Howitzer105);
        assert!(state.settle_remaining() > 0.4);
        assert!(!state.reticle_valid());
        let mut steps = 0;
        while state.settle_remaining() > 0.0 && steps < 200 {
            state.step(1.0 / 128.0, &physics, player, 100.0, true);
            steps += 1;
        }
        assert!(state.settle_remaining() == 0.0);
        assert!(state.reticle_valid());
        assert!(state.begin_fire().is_some());
        assert!(!state.reticle_valid(), "a fired weapon is cooling down");
        assert!(state.cooldown_remaining() > 4.0);
    }

    #[test]
    fn aim_movement_rearms_the_settle_gate() {
        let physics = HybridPhysicsWorld::new(1.0 / 128.0);
        let player = Vec3::new(0.0, 0.0, 0.0);
        let mut state = GunshipState::new();
        state.toggle(player, 0.0);
        state.select(GunshipWeapon::Bofors40);
        state.apply_look(8.0, 0.0, DRONE_LOOK_SENSITIVITY);
        state.step(1.0 / 128.0, &physics, player, 100.0, true);
        assert!(state.settle_remaining() > 0.3);
        // A still aim drains it; a new nudge re-arms it.
        for _ in 0..60 {
            state.step(1.0 / 128.0, &physics, player, 100.0, true);
        }
        assert_eq!(state.settle_remaining(), 0.0);
        state.apply_look(0.0, -6.0, DRONE_LOOK_SENSITIVITY);
        state.step(1.0 / 128.0, &physics, player, 100.0, true);
        assert!(state.settle_remaining() > 0.3);
    }

    #[test]
    fn leaving_gta_or_dying_puts_the_drone_down() {
        let physics = HybridPhysicsWorld::new(1.0 / 128.0);
        let player = Vec3::new(0.0, 0.0, 0.0);
        let mut state = GunshipState::new();
        state.toggle(player, 0.0);
        state.step(1.0 / 128.0, &physics, player, 0.0, true);
        assert!(!state.active());
        state.toggle(player, 0.0);
        state.step(1.0 / 128.0, &physics, player, 100.0, false);
        assert!(!state.active());
    }
}
