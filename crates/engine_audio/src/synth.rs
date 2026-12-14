use std::sync::Arc;
use kira::Frame;
use kira::sound::static_sound::{StaticSoundData, StaticSoundSettings};

const SAMPLE_RATE: u32 = 44_100;

fn make_sound(samples: Vec<f32>) -> StaticSoundData {
    let frames: Vec<Frame> = samples.into_iter().map(Frame::from_mono).collect();
    StaticSoundData {
        sample_rate: SAMPLE_RATE,
        frames: Arc::from(frames),
        settings: StaticSoundSettings::default(),
        slice: None,
    }
}

fn lcg_noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    ((*seed >> 9) as f32 / (1u32 << 23) as f32) * 2.0 - 1.0
}

pub fn gunshot(heavy: bool) -> StaticSoundData {
    let dur = if heavy { 0.34 } else { 0.22 };
    let n = (SAMPLE_RATE as f32 * dur) as usize;
    let mut seed = if heavy { 0xDEADBEEF } else { 0xCAFEBABE };
    let mut out = Vec::with_capacity(n);
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let punch = (2.0 * std::f32::consts::PI * (if heavy { 110.0 } else { 170.0 }) * t * (-t * 14.0).exp()).sin();
        let noise = lcg_noise(&mut seed);
        lp += 0.35 * (noise - lp);
        let env = (-t * (if heavy { 11.0 } else { 18.0 })).exp();
        out.push(((punch * 0.55 + lp * 0.85) * env).clamp(-0.95, 0.95));
    }
    make_sound(out)
}

pub fn hitmarker(headshot: bool) -> StaticSoundData {
    let dur = if headshot { 0.14 } else { 0.08 };
    let n = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let f1 = if headshot { 1950.0 } else { 1250.0 };
        let f2 = if headshot { 2850.0 } else { 1650.0 };
        let sig = (2.0 * std::f32::consts::PI * f1 * t).sin() * 0.6
            + (2.0 * std::f32::consts::PI * f2 * t).sin() * 0.4;
        let env = (-t * 42.0).exp();
        out.push(sig * env * 0.65);
    }
    make_sound(out)
}

pub fn helmet_dink() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.24) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let ring = (2.0 * std::f32::consts::PI * 2420.0 * t).sin() * 0.55
            + (2.0 * std::f32::consts::PI * 3680.0 * t).sin() * 0.45;
        let env = (-t * 18.0).exp();
        out.push(ring * env * 0.7);
    }
    make_sound(out)
}

pub fn explosion() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.95) as usize;
    let mut seed = 0x12345678u32;
    let mut out = Vec::with_capacity(n);
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let sub = (2.0 * std::f32::consts::PI * (65.0 * (-t * 2.2).exp() + 28.0) * t).sin();
        let n_sample = lcg_noise(&mut seed);
        lp += 0.08 * (n_sample - lp);
        let env = (-t * 3.4).exp();
        out.push(((sub * 0.7 + lp * 1.1) * env).clamp(-0.98, 0.98));
    }
    make_sound(out)
}

pub fn footstep(snow: bool) -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.11) as usize;
    let mut seed = if snow { 0x99887766 } else { 0x11223344 };
    let mut out = Vec::with_capacity(n);
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let noise = lcg_noise(&mut seed);
        lp += (if snow { 0.45 } else { 0.18 }) * (noise - lp);
        let crunch = if snow { (t * 140.0).sin().abs() * 0.5 + 0.5 } else { 1.0 };
        let env = (t * 65.0).min(1.0) * (-t * 28.0).exp();
        out.push(lp * crunch * env * 0.42);
    }
    make_sound(out)
}

pub fn whiz_crack() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.12) as usize;
    let mut seed = 0x55AA33CCu32;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let snap = (2.0 * std::f32::consts::PI * (3200.0 - t * 18000.0).max(400.0) * t).sin();
        let env = (-t * 36.0).exp();
        out.push((snap * 0.4 + lcg_noise(&mut seed) * 0.45) * env * 0.55);
    }
    make_sound(out)
}

pub fn glass_wood_break(is_glass: bool) -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.25) as usize;
    let mut seed = if is_glass { 0x77771111 } else { 0x33332222 };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let tone = if is_glass {
            (2.0 * std::f32::consts::PI * 4100.0 * t).sin() * 0.5
        } else {
            (2.0 * std::f32::consts::PI * 240.0 * t).sin() * 0.5
        };
        let env = (-t * 16.0).exp();
        out.push((tone + lcg_noise(&mut seed) * 0.6) * env * 0.55);
    }
    make_sound(out)
}

pub fn flash_ring() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 1.4) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let sig = (2.0 * std::f32::consts::PI * 3950.0 * t).sin();
        let env = (t * 8.0).min(1.0) * (-t * 1.6).exp();
        out.push(sig * env * 0.35);
    }
    make_sound(out)
}

/// Subtle, seamless downtown breeze & distant urban air bed (no harsh sine drones).
pub fn city_ambience_loop() -> StaticSoundData {
    let dur = 6.0;
    let n = (SAMPLE_RATE as f32 * dur) as usize;
    let mut raw = Vec::with_capacity(n + 4410);
    let mut seed = 0x517CC1B7u32;
    let mut b0 = 0.0f32;
    let mut b1 = 0.0f32;
    for _ in 0..(n + 4410) {
        let wn = lcg_noise(&mut seed);
        b0 += 0.008 * (wn - b0);
        b1 += 0.045 * (wn - b1);
        raw.push((b0 * 0.55 + b1 * 0.14) * 0.16);
    }
    // Seamless overlap-crossfade of tail into head so loop has zero pulsing
    let xfade = 4410usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let s = if i < xfade {
            let a = i as f32 / xfade as f32;
            raw[i] * a + raw[n + i] * (1.0 - a)
        } else {
            raw[i]
        };
        out.push(s.clamp(-0.25, 0.25));
    }
    make_sound(out).loop_region(..)
}

/// Very subtle, soft electrical relay/neon tick (no harsh 120Hz buzz).
pub fn neon_buzz() -> StaticSoundData {
    let dur = 0.8;
    let n = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    let mut seed = 0xA11CE404u32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        lp += 0.12 * (lcg_noise(&mut seed) - lp);
        let env = (t / 0.12).min(1.0) * (-t * 3.5).exp();
        out.push(lp * env * 0.12);
    }
    make_sound(out)
}

/// Soft distant filtered air pass-by overhead (no sine-wave whistle).
pub fn skytrain_whoosh() -> StaticSoundData {
    let dur = 3.2;
    let n = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    let mut seed = 0x77A19001u32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let u = (t / dur) * 2.0 - 1.0;
        let bell = (-u * u * 3.2).exp();
        lp += (0.025 + bell * 0.035) * (lcg_noise(&mut seed) - lp);
        out.push((lp * bell * 0.22).clamp(-0.35, 0.35));
    }
    make_sound(out)
}
