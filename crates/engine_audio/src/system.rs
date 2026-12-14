use std::collections::HashMap;
use glam::Vec3;
use kira::sound::static_sound::StaticSoundData;
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Panning};

use crate::synth;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundId {
    RifleShot,
    SniperShot,
    PistolShot,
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
}

/// Manages 2D/spatialized audio playback and indoor/outdoor attenuation state.
pub struct AudioSystem {
    manager: Option<AudioManager<DefaultBackend>>,
    bank: HashMap<SoundId, StaticSoundData>,
    listener_pos: Vec3,
    listener_right: Vec3,
    pub indoor_factor: f32,
}

impl AudioSystem {
    pub fn new() -> Self {
        let manager = AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()).ok();
        let mut bank = HashMap::new();
        bank.insert(SoundId::RifleShot, synth::gunshot(false));
        bank.insert(SoundId::SniperShot, synth::gunshot(true));
        bank.insert(SoundId::PistolShot, synth::gunshot(false));
        bank.insert(SoundId::HitmarkerBody, synth::hitmarker(false));
        bank.insert(SoundId::HitmarkerHead, synth::hitmarker(true));
        bank.insert(SoundId::HelmetDink, synth::helmet_dink());
        bank.insert(SoundId::Explosion, synth::explosion());
        bank.insert(SoundId::FootstepSnow, synth::footstep(true));
        bank.insert(SoundId::FootstepConcrete, synth::footstep(false));
        bank.insert(SoundId::BulletWhiz, synth::whiz_crack());
        bank.insert(SoundId::WoodBreak, synth::glass_wood_break(false));
        bank.insert(SoundId::GlassBreak, synth::glass_wood_break(true));
        bank.insert(SoundId::FlashRing, synth::flash_ring());
        bank.insert(SoundId::SmokeHiss, synth::footstep(true));
        bank.insert(SoundId::CityAmbience, synth::city_ambience_loop());
        bank.insert(SoundId::NeonBuzz, synth::neon_buzz());
        bank.insert(SoundId::SkytrainWhoosh, synth::skytrain_whoosh());

        Self {
            manager,
            bank,
            listener_pos: Vec3::ZERO,
            listener_right: Vec3::X,
            indoor_factor: 0.0,
        }
    }

    pub fn update_listener(&mut self, pos: Vec3, right: Vec3, indoor_factor: f32) {
        self.listener_pos = pos;
        self.listener_right = right.normalize_or_zero();
        self.indoor_factor = indoor_factor.clamp(0.0, 1.0);
    }

    pub fn play_2d(&mut self, id: SoundId, volume_db: f32) {
        let Some(mgr) = self.manager.as_mut() else { return };
        let Some(data) = self.bank.get(&id) else { return };
        let mut s = data.clone();
        s.settings.volume = kira::Value::Fixed(Decibels(volume_db));
        let _ = mgr.play(s);
    }

    pub fn play_3d(&mut self, id: SoundId, pos: Vec3, base_db: f32) {
        let Some(mgr) = self.manager.as_mut() else { return };
        let Some(data) = self.bank.get(&id) else { return };
        let delta = pos - self.listener_pos;
        let dist = delta.length().max(1.0);
        let atten_db = -20.0 * (dist / 2.5).max(1.0).log10() + self.indoor_factor * 1.5;
        let total_db = (base_db + atten_db).max(-45.0);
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
