use glam::Vec3;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle};
use kira::sound::streaming::{StreamingSoundData, StreamingSoundHandle};
use kira::sound::{FromFileError, PlaybackState};
use kira::{
    AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Panning, StartTime, Tween,
};
use rand::RngExt;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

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
    /// Dry, non-tonal transient for an ordinary bullet strike on a hard
    /// surface. Exists so metal/concrete hits never borrow a ringing cue.
    SurfaceImpact,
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

    /// Tonal cue that reads as a whistle or ring rather than an impact: the
    /// 3.9 kHz tinnitus mask, the flashbang ring, the helmet dink and the
    /// metallic casing ping. Ordinary surface hits must not select any of
    /// these. [`Self::BulletWhiz`] is deliberately excluded: it is a 120 ms
    /// projectile snap that stays reserved for genuine pass-by and ricochet.
    pub const fn is_ringing_cue(self) -> bool {
        matches!(
            self,
            Self::Tinnitus | Self::FlashRing | Self::HelmetDink | Self::CasingBounce
        )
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

struct RadioTrack {
    path: PathBuf,
    title: String,
}

enum RadioHandle {
    Streaming(StreamingSoundHandle<FromFileError>),
    Static(StaticSoundHandle),
}

impl RadioHandle {
    fn state(&self) -> PlaybackState {
        match self {
            Self::Streaming(handle) => handle.state(),
            Self::Static(handle) => handle.state(),
        }
    }

    fn pause(&mut self) {
        match self {
            Self::Streaming(handle) => handle.pause(Tween::default()),
            Self::Static(handle) => handle.pause(Tween::default()),
        }
    }

    fn resume(&mut self) {
        match self {
            Self::Streaming(handle) => handle.resume_at(StartTime::Immediate, Tween::default()),
            Self::Static(handle) => handle.resume_at(StartTime::Immediate, Tween::default()),
        }
    }

    fn stop(&mut self) {
        match self {
            Self::Streaming(handle) => handle.stop(Tween::default()),
            Self::Static(handle) => handle.stop(Tween::default()),
        }
    }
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
    radio_tracks: Vec<RadioTrack>,
    radio_current: Option<usize>,
    radio_history: Vec<usize>,
    radio_handle: Option<RadioHandle>,
    radio_paused: bool,
}

impl AudioSystem {
    pub fn new() -> Self {
        let manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()).ok();
        let dry = build_dry_bank();
        let muffled = dry
            .iter()
            .map(|(id, data)| (*id, synth::muffle(data)))
            .collect();
        let radio_tracks = load_radio_tracks();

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
            radio_tracks,
            radio_current: None,
            radio_history: Vec::new(),
            radio_handle: None,
            radio_paused: false,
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
        let radio_finished = self
            .radio_handle
            .as_ref()
            .is_some_and(|handle| handle.state() == PlaybackState::Stopped);
        if radio_finished {
            self.radio_handle = None;
            self.radio_paused = false;
            self.radio_next();
        }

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

    /// Starts a random station track unless a radio track is already active.
    pub fn radio_start(&mut self) {
        if self
            .radio_handle
            .as_ref()
            .is_some_and(|handle| handle.state() != PlaybackState::Stopped)
        {
            return;
        }
        self.radio_next();
    }

    /// Pauses radio playback only if a track is currently active (never starts one).
    pub fn radio_pause(&mut self) {
        if let Some(handle) = self.radio_handle.as_mut() {
            if !self.radio_paused {
                handle.pause();
                self.radio_paused = true;
            }
        }
    }

    /// Toggles radio playback, starting a random song when the station is idle.
    pub fn radio_toggle_pause(&mut self) {
        if self
            .radio_handle
            .as_ref()
            .is_none_or(|handle| handle.state() == PlaybackState::Stopped)
        {
            self.radio_handle = None;
            self.radio_paused = false;
            self.radio_start();
            return;
        }
        let Some(handle) = self.radio_handle.as_mut() else {
            return;
        };
        if self.radio_paused {
            handle.resume();
        } else {
            handle.pause();
        }
        self.radio_paused = !self.radio_paused;
    }

    /// Skips forward to another randomly selected track.
    pub fn radio_next(&mut self) {
        if self.radio_tracks.is_empty() {
            return;
        }
        let mut rng = rand::rng();
        let mut next = rng.random_range(0..self.radio_tracks.len());
        if self.radio_tracks.len() > 1 {
            while Some(next) == self.radio_current {
                next = rng.random_range(0..self.radio_tracks.len());
            }
        }
        self.play_radio_track(next, true);
    }

    /// Returns to the last played track, or picks a random track if there is no history.
    pub fn radio_previous(&mut self) {
        let index = self.radio_history.pop().or_else(|| {
            if self.radio_tracks.len() > 1 {
                self.radio_current.map(|current| {
                    (current + self.radio_tracks.len() - 1) % self.radio_tracks.len()
                })
            } else {
                self.radio_current
            }
        });
        if let Some(index) = index {
            self.play_radio_track(index, false);
        } else {
            self.radio_next();
        }
    }

    pub fn radio_track_title(&self) -> Option<&str> {
        self.radio_current
            .and_then(|index| self.radio_tracks.get(index))
            .map(|track| track.title.as_str())
    }

    pub fn radio_paused(&self) -> bool {
        self.radio_paused
    }

    fn play_radio_track(&mut self, index: usize, record_history: bool) {
        let Some(track) = self.radio_tracks.get(index) else {
            return;
        };
        let path = track.path.clone();
        let title = track.title.clone();
        if record_history
            && let Some(current) = self.radio_current
            && current != index
        {
            if self.radio_history.len() == 32 {
                self.radio_history.remove(0);
            }
            self.radio_history.push(current);
        }
        if let Some(handle) = self.radio_handle.as_mut() {
            handle.stop();
        }
        self.radio_handle = None;
        self.radio_current = None;
        self.radio_paused = false;

        let Some(manager) = self.manager.as_mut() else {
            eprintln!("[radio] audio device unavailable; cannot play {title}");
            return;
        };
        let data = load_radio_audio(&path)
            .and_then(|bytes| StreamingSoundData::from_cursor(Cursor::new(bytes)));
        let handle = match data {
            Ok(data) => manager
                .play(data.volume(-10.0))
                .map(RadioHandle::Streaming)
                .map_err(|error| error.to_string()),
            Err(stream_error) => {
                eprintln!("[radio] {title} needs static fallback: {stream_error}");
                match load_radio_audio(&path)
                    .and_then(|bytes| StaticSoundData::from_cursor(Cursor::new(bytes)))
                {
                    Ok(data) => manager
                        .play(data.volume(-10.0))
                        .map(RadioHandle::Static)
                        .map_err(|error| error.to_string()),
                    Err(static_error) => Err(format!(
                        "streaming failed ({stream_error}); static decode failed ({static_error})"
                    )),
                }
            }
        };
        match handle {
            Ok(handle) => {
                println!("[radio] playing {title}");
                self.radio_current = Some(index);
                self.radio_handle = Some(handle);
            }
            Err(error) => eprintln!("[radio] could not play {title}: {error}"),
        }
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

/// Synthesizes the dry sample bank. Kept independent of the audio backend so
/// cue definitions (which ID maps to which sample) can be tested on machines
/// with no output device.
fn build_dry_bank() -> HashMap<SoundId, StaticSoundData> {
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
    // Reuses the concrete transient generator (a ~35 ms low-passed noise
    // burst): no tonal component, so an ordinary hit cannot ring.
    dry.insert(SoundId::SurfaceImpact, synth::footstep(false));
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
    dry
}

fn load_radio_tracks() -> Vec<RadioTrack> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/radio");
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!("[radio] no tracks at {}: {error}", root.display());
            return Vec::new();
        }
    };
    let mut tracks: Vec<RadioTrack> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"))
        })
        .map(|path| RadioTrack {
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path,
        })
        .collect();
    tracks.sort_by(|left, right| left.title.cmp(&right.title));
    println!("[radio] found {} MP3 tracks", tracks.len());
    tracks
}

fn load_radio_audio(path: &Path) -> Result<Vec<u8>, FromFileError> {
    let mut bytes = std::fs::read(path)?;
    if bytes.len() >= 10 && &bytes[..3] == b"ID3" {
        // Skip embedded cover art and metadata so probing starts at MPEG frames.
        let tag_len = ((u32::from(bytes[6]) & 0x7f) << 21)
            | ((u32::from(bytes[7]) & 0x7f) << 14)
            | ((u32::from(bytes[8]) & 0x7f) << 7)
            | (u32::from(bytes[9]) & 0x7f);
        let footer_len = if bytes[3] == 4 && bytes[5] & 0x10 != 0 {
            10
        } else {
            0
        };
        let audio_start = (10 + tag_len as usize + footer_len).min(bytes.len());
        bytes.drain(..audio_start);
    }
    Ok(bytes)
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

    #[test]
    fn surface_impact_is_a_banked_dry_cue_and_ring_cues_stay_ringing() {
        let bank = build_dry_bank();
        assert!(
            bank.contains_key(&SoundId::SurfaceImpact),
            "ordinary impacts need a real dry sample, not a silent fallback"
        );
        assert!(!SoundId::SurfaceImpact.is_ringing_cue());
        // Intentional ring masks must stay available: helmet ricochet and
        // flashbang feedback are the positive controls for this fix.
        for id in [
            SoundId::Tinnitus,
            SoundId::FlashRing,
            SoundId::HelmetDink,
            SoundId::CasingBounce,
        ] {
            assert!(id.is_ringing_cue(), "{id:?} should be a ringing cue");
            assert!(bank.contains_key(&id), "{id:?} must stay in the bank");
        }
        assert!(
            !SoundId::BulletWhiz.is_ringing_cue(),
            "the brief projectile snap stays reserved for real pass/ricochet"
        );
        assert!(bank.contains_key(&SoundId::BulletWhiz));
    }

    #[test]
    fn radio_playlist_tracks_are_sorted_and_stream_decodable() {
        let tracks = load_radio_tracks();
        if tracks.is_empty() {
            return;
        }
        assert!(tracks.windows(2).all(|pair| pair[0].title <= pair[1].title));
        for track in tracks {
            assert!(
                track
                    .path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
            );
            let bytes = load_radio_audio(&track.path).unwrap();
            if let Err(stream_error) = StreamingSoundData::from_cursor(Cursor::new(bytes.clone())) {
                eprintln!(
                    "[radio-test] static fallback for {}: {stream_error}",
                    track.title
                );
                let data = StaticSoundData::from_cursor(Cursor::new(bytes))
                    .unwrap_or_else(|error| panic!("decode {}: {error}", track.path.display()));
                assert!(!data.duration().is_zero());
            }
        }
    }
}
