use glam::Vec3;
use kira::sound::static_sound::StaticSoundData;
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Panning};
use std::collections::HashMap;

use crate::synth;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundId {
    RifleShot,
    SniperShot,
    PistolShot,
    SmgShot,
    ShotgunShot,
    HitmarkerBody,
    HitmarkerHead,
    HelmetDink,
    Explosion,
    FootstepSnow,
    FootstepConcrete,
    BulletWhiz,
    WoodBreak,
    GlassBreak,
    FlashRing,
    SmokeHiss,
    CityAmbience,
    NeonBuzz,
    SkytrainWhoosh,
    SuppressedShot,
    CasingBounce,
    DryFire,
    MagRelease,
    MagDraw,
    MagInsert,
    BoltRack,
    MedWrap,
    Splint,
    Tinnitus,
}

impl SoundId {
    /// Cabinet sounds that a suppressor replaces with a subdued report.
    pub fn suppressed_variant(self) -> Self {
        match self {
            Self::RifleShot
            | Self::SniperShot
            | Self::PistolShot
            | Self::SmgShot
            | Self::ShotgunShot => Self::SuppressedShot,
            other => other,
        }
    }

    /// Relative loudness used by the AI hearing model. Suppressed variants are
    /// already mapped by the caller, so these are the dry values.
    pub const fn noise_radius(self) -> f32 {
        match self {
            Self::RifleShot => 46.0,
            Self::SniperShot => 64.0,
            Self::PistolShot => 38.0,
            Self::SmgShot => 32.0,
            Self::ShotgunShot => 52.0,
            Self::SuppressedShot => 9.0,
            Self::Explosion => 72.0,
            _ => 0.0,
        }
    }
}

/// The five authored acoustic volumes of the Hong Kong map. The gameplay side
/// classifies the listener's position and hands the zone to the audio system,
/// which owns the reverb/occlusion response.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AcousticZone {
    OpenStreet,
    NarrowAlley,
    GlassAtrium,
    ConcreteStairwell,
    MtrTunnel,
}

impl AcousticZone {
    pub const ALL: [AcousticZone; 5] = [
        Self::OpenStreet,
        Self::NarrowAlley,
        Self::GlassAtrium,
        Self::ConcreteStairwell,
        Self::MtrTunnel,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenStreet => "OPEN STREET",
            Self::NarrowAlley => "NARROW ALLEY",
            Self::GlassAtrium => "GLASS ATRIUM",
            Self::ConcreteStairwell => "CONCRETE STAIRWELL",
            Self::MtrTunnel => "MTR TUNNEL",
        }
    }

    /// `wet` is the linear reverb send, `decay` the echo tail in seconds,
    /// `early_delay` the first reflection in seconds and `occlusion_lp` how
    /// strongly walls muffle sources heard from inside this volume.
    pub const fn profile(self) -> AcousticProfile {
        match self {
            Self::OpenStreet => AcousticProfile {
                wet: 0.18,
                decay: 1.5,
                early_delay: 0.062,
                occlusion_lp: 0.30,
            },
            Self::NarrowAlley => AcousticProfile {
                wet: 0.46,
                decay: 2.4,
                early_delay: 0.044,
                occlusion_lp: 0.50,
            },
            Self::GlassAtrium => AcousticProfile {
                wet: 0.34,
                decay: 3.0,
                early_delay: 0.030,
                occlusion_lp: 0.26,
            },
            Self::ConcreteStairwell => AcousticProfile {
                wet: 0.62,
                decay: 1.3,
                early_delay: 0.017,
                occlusion_lp: 0.76,
            },
            Self::MtrTunnel => AcousticProfile {
                wet: 0.74,
                decay: 3.6,
                early_delay: 0.021,
                occlusion_lp: 0.82,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcousticProfile {
    pub wet: f32,
    pub decay: f32,
    pub early_delay: f32,
    pub occlusion_lp: f32,
}

impl Default for AcousticProfile {
    fn default() -> Self {
        AcousticZone::OpenStreet.profile()
    }
}

/// Delay of the first city-canyon echo for a distant shot, per the v0.2.1
/// design target of 180-450 ms. Close or suppressed shots do not echo.
pub fn canyon_echo_delay(distance_m: f32, suppressed: bool) -> Option<f32> {
    if suppressed || distance_m < 12.0 {
        return None;
    }
    let t = ((distance_m - 12.0) / 68.0).clamp(0.0, 1.0);
    Some((0.18 + 0.27 * t).min(0.45))
}

/// Extra attenuation in dB for a source behind geometry (0 = clear line of
/// sight, 1 = fully occluded). Kept pure so the rule is unit-testable.
pub fn occlusion_attenuation_db(occlusion: f32) -> f32 {
    -14.0 * occlusion.clamp(0.0, 1.0)
}

struct PendingSound {
    delay: f32,
    id: SoundId,
    pos: Vec3,
    db: f32,
    muffled: bool,
}

/// Manages 2D/spatialized audio playback plus the v0.2.1 acoustic model:
/// per-zone reverb wet/decay, wall low-pass occlusion and scheduled canyon
/// echoes. All processing is sample-bank based, so no GPU/DSP backend is
/// required and the timing rules are deterministic.
pub struct AudioSystem {
    manager: Option<AudioManager<DefaultBackend>>,
    dry: HashMap<SoundId, StaticSoundData>,
    muffled: HashMap<SoundId, StaticSoundData>,
    listener_pos: Vec3,
    listener_right: Vec3,
    pub indoor_factor: f32,
    zone: AcousticZone,
    pending: Vec<PendingSound>,
    tinnitus_timer: f32,
}

impl AudioSystem {
    pub fn new() -> Self {
        let manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()).ok();
        let mut dry = HashMap::new();
        dry.insert(SoundId::RifleShot, synth::gunshot(false));
        dry.insert(SoundId::SniperShot, synth::gunshot(true));
        dry.insert(SoundId::PistolShot, synth::gunshot(false));
        dry.insert(SoundId::SmgShot, synth::smg_shot());
        dry.insert(SoundId::ShotgunShot, synth::shotgun_shot());
        dry.insert(SoundId::HitmarkerBody, synth::hitmarker(false));
        dry.insert(SoundId::HitmarkerHead, synth::hitmarker(true));
        dry.insert(SoundId::HelmetDink, synth::helmet_dink());
        dry.insert(SoundId::Explosion, synth::explosion());
        dry.insert(SoundId::FootstepSnow, synth::footstep(true));
        dry.insert(SoundId::FootstepConcrete, synth::footstep(false));
        dry.insert(SoundId::BulletWhiz, synth::whiz_crack());
        dry.insert(SoundId::WoodBreak, synth::glass_wood_break(false));
        dry.insert(SoundId::GlassBreak, synth::glass_wood_break(true));
        dry.insert(SoundId::FlashRing, synth::flash_ring());
        dry.insert(SoundId::SmokeHiss, synth::footstep(true));
        dry.insert(SoundId::CityAmbience, synth::city_ambience_loop());
        dry.insert(SoundId::NeonBuzz, synth::neon_buzz());
        dry.insert(SoundId::SkytrainWhoosh, synth::skytrain_whoosh());
        dry.insert(SoundId::SuppressedShot, synth::suppressed_shot());
        dry.insert(SoundId::CasingBounce, synth::casing_bounce());
        dry.insert(SoundId::DryFire, synth::dry_fire());
        dry.insert(SoundId::MagRelease, synth::reload_click(0));
        dry.insert(SoundId::MagDraw, synth::reload_click(1));
        dry.insert(SoundId::MagInsert, synth::reload_click(2));
        dry.insert(SoundId::BoltRack, synth::reload_click(3));
        dry.insert(SoundId::MedWrap, synth::med_wrap());
        dry.insert(SoundId::Splint, synth::splint_crack());
        dry.insert(SoundId::Tinnitus, synth::tinnitus());
        let muffled = dry
            .iter()
            .map(|(id, data)| (*id, synth::muffle(data)))
            .collect();

        Self {
            manager,
            dry,
            muffled,
            listener_pos: Vec3::ZERO,
            listener_right: Vec3::X,
            indoor_factor: 0.0,
            zone: AcousticZone::OpenStreet,
            pending: Vec::new(),
            tinnitus_timer: 0.0,
        }
    }

    pub fn update_listener(&mut self, pos: Vec3, right: Vec3, indoor_factor: f32) {
        self.listener_pos = pos;
        self.listener_right = right.normalize_or_zero();
        self.indoor_factor = indoor_factor.clamp(0.0, 1.0);
    }

    pub fn set_acoustic_zone(&mut self, zone: AcousticZone) {
        self.zone = zone;
    }

    pub fn acoustic_zone(&self) -> AcousticZone {
        self.zone
    }

    pub fn acoustic_profile(&self) -> AcousticProfile {
        self.zone.profile()
    }

    /// Schedules a 3 kHz ringing mask after a helmet ricochet or flashbang.
    pub fn trigger_tinnitus(&mut self, duration: f32) {
        if duration > self.tinnitus_timer {
            self.tinnitus_timer = duration;
            self.play_2d(SoundId::Tinnitus, -7.0);
        }
    }

    pub fn tinnitus_remaining(&self) -> f32 {
        self.tinnitus_timer
    }

    /// Advances scheduled echoes and status timers. Must be called once per
    /// simulation step before playback of newly queued sounds.
    pub fn update(&mut self, dt: f32) {
        self.tinnitus_timer = (self.tinnitus_timer - dt).max(0.0);
        if self.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let mut remaining = Vec::with_capacity(pending.len());
        for mut p in pending {
            p.delay -= dt;
            if p.delay <= 0.0 {
                self.play_3d_internal(p.id, p.pos, p.db, p.muffled);
            } else {
                remaining.push(p);
            }
        }
        self.pending = remaining;
    }

    pub fn play_2d(&mut self, id: SoundId, volume_db: f32) {
        let Some(mgr) = self.manager.as_mut() else {
            return;
        };
        let Some(data) = self.dry.get(&id) else {
            return;
        };
        let mut s = data.clone();
        s.settings.volume = kira::Value::Fixed(Decibels(volume_db));
        let _ = mgr.play(s);
    }

    pub fn play_3d(&mut self, id: SoundId, pos: Vec3, base_db: f32) {
        self.play_3d_internal(id, pos, base_db, false);
    }

    /// Plays a source that may be behind geometry. `occlusion` 0..1 is produced
    /// by the gameplay raycast; >= 0.45 swaps to the low-pass bank and the rest
    /// maps to distance-like attenuation.
    pub fn play_3d_occluded(&mut self, id: SoundId, pos: Vec3, base_db: f32, occlusion: f32) {
        let occl = occlusion.clamp(0.0, 1.0);
        let db = base_db + occlusion_attenuation_db(occl);
        self.play_3d_internal(id, pos, db, occl >= 0.45);
    }

    /// Weapon report with distance-driven city-canyon echoes. `distance` is the
    /// listener-to-muzzle distance in metres. Suppressed shots omit the echo.
    pub fn play_gunshot(
        &mut self,
        id: SoundId,
        pos: Vec3,
        base_db: f32,
        suppressed: bool,
        distance: f32,
        occlusion: f32,
    ) {
        let id = if suppressed {
            id.suppressed_variant()
        } else {
            id
        };
        self.play_3d_occluded(id, pos, base_db, occlusion);
        let Some(delay) = canyon_echo_delay(distance, suppressed) else {
            return;
        };
        let profile = self.zone.profile();
        let wet_db = 20.0 * profile.wet.max(0.001).log10();
        // Two taps: first canyon reflection, then the longer zone tail.
        self.pending.push(PendingSound {
            delay,
            id,
            pos,
            db: base_db + wet_db * 0.55 - 7.0,
            muffled: true,
        });
        if profile.wet > 0.25 {
            self.pending.push(PendingSound {
                delay: delay + profile.decay * 0.35,
                id,
                pos,
                db: base_db + wet_db - 11.0,
                muffled: true,
            });
        }
    }

    fn play_3d_internal(&mut self, id: SoundId, pos: Vec3, base_db: f32, muffled: bool) {
        let Some(mgr) = self.manager.as_mut() else {
            return;
        };
        let bank = if muffled { &self.muffled } else { &self.dry };
        let Some(data) = bank.get(&id) else { return };
        let delta = pos - self.listener_pos;
        let dist = delta.length();
        let atten_db = -20.0 * (dist / 2.5).max(1.0).log10() + self.indoor_factor * 1.5;
        let mut total_db = (base_db + atten_db).max(-45.0);
        if muffled {
            total_db -= 3.0;
        }
        if total_db <= -44.0 {
            return;
        }
        let pan = if dist > 0.2 {
            (delta.normalize().dot(self.listener_right) * 0.5 + 0.5).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let mut s = data.clone();
        s.settings.volume = kira::Value::Fixed(Decibels(total_db));
        s.settings.panning = kira::Value::Fixed(Panning(pan));
        let _ = mgr.play(s);
    }
}

impl Default for AudioSystem {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_and_stairwell_are_wetter_than_open_street() {
        let street = AcousticZone::OpenStreet.profile();
        let tunnel = AcousticZone::MtrTunnel.profile();
        let stairs = AcousticZone::ConcreteStairwell.profile();
        assert!(tunnel.wet > street.wet);
        assert!(stairs.wet > street.wet);
        assert!(tunnel.decay > stairs.decay);
        assert!(tunnel.occlusion_lp > street.occlusion_lp);
    }

    #[test]
    fn canyon_echo_stays_inside_180_to_450_ms() {
        assert_eq!(canyon_echo_delay(4.0, false), None);
        let near = canyon_echo_delay(20.0, false).unwrap();
        let far = canyon_echo_delay(90.0, false).unwrap();
        assert!((0.18..=0.45).contains(&near));
        assert!((0.18..=0.45).contains(&far));
        assert!(far > near);
        assert_eq!(canyon_echo_delay(30.0, true), None);
    }

    #[test]
    fn occlusion_maps_to_bounded_attenuation() {
        assert_eq!(occlusion_attenuation_db(0.0), 0.0);
        assert_eq!(occlusion_attenuation_db(1.0), -14.0);
        assert!(occlusion_attenuation_db(0.5) < 0.0);
        assert!(occlusion_attenuation_db(4.0) >= -14.0);
    }

    #[test]
    fn suppressor_only_changes_gunshot_family() {
        assert_eq!(
            SoundId::RifleShot.suppressed_variant(),
            SoundId::SuppressedShot
        );
        assert_eq!(SoundId::MagInsert.suppressed_variant(), SoundId::MagInsert);
        assert!(SoundId::SuppressedShot.noise_radius() < SoundId::RifleShot.noise_radius());
    }
}
