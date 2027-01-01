use kira::Frame;
use kira::sound::static_sound::{StaticSoundData, StaticSoundSettings};
use std::sync::Arc;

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
        let punch = (2.0
            * std::f32::consts::PI
            * (if heavy { 110.0 } else { 170.0 })
            * t
            * (-t * 14.0).exp())
        .sin();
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
        let crunch = if snow {
            (t * 140.0).sin().abs() * 0.5 + 0.5
        } else {
            1.0
        };
        let env = (t * 65.0).min(1.0) * (-t * 28.0).exp();
        out.push(lp * crunch * env * 0.42);
    }
    make_sound(out)
}

/// Builds a pre-filtered "through a wall" variant of any synthesized sample so
/// gameplay code can swap in a muffled bank without real-time DSP.
pub fn muffle(data: &StaticSoundData) -> StaticSoundData {
    let mut lp = 0.0f32;
    let mut out = Vec::with_capacity(data.frames.len());
    for frame in data.frames.iter() {
        lp += 0.085 * (frame.left - lp);
        out.push(lp * 0.82);
    }
    make_sound(out)
}

/// Layered suppressed pistol report: tight baffle sub-thump, muted air puff,
/// and a crisp mechanical slide-action snap.
pub fn suppressed_shot() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.16) as usize;
    let mut seed = 0x5EEDBEEFu32;
    let mut out = Vec::with_capacity(n);
    let mut lp_puff = 0.0f32;
    let mut lp_body = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let white = lcg_noise(&mut seed);
        // Tight sub-baffle thump sweeping down from 210 Hz -> 68 Hz
        let freq = 68.0 + 142.0 * (-t * 48.0).exp();
        let thump = (2.0 * std::f32::consts::PI * freq * t).sin() * (-t * 36.0).exp();
        // Band-shaped suppressor gas puff
        lp_puff += 0.24 * (white - lp_puff);
        lp_body += 0.06 * (lp_puff - lp_body);
        let puff = (lp_puff - lp_body * 0.7) * (-t * 26.0).exp();
        // Subtle mechanical slide cycle snap around 28 ms
        let dt_slide = t - 0.028;
        let slide = if dt_slide >= 0.0 {
            let s_env = (-dt_slide * 140.0).exp();
            let metallic =
                (2.0 * std::f32::consts::PI * 1950.0 * dt_slide).sin() * 0.45 + white * 0.55;
            metallic * s_env * 0.22
        } else {
            0.0
        };
        let sig = thump * 0.52 + puff * 0.58 + slide;
        out.push((sig * 0.41).clamp(-0.92, 0.92));
    }
    make_sound(out)
}

pub fn casing_bounce() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.18) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let ping = (2.0 * std::f32::consts::PI * 3400.0 * t).sin()
            + (2.0 * std::f32::consts::PI * 5200.0 * t).sin() * 0.5;
        let env = (t * 240.0).min(1.0) * (-t * 26.0).exp();
        out.push(ping * env * 0.28);
    }
    make_sound(out)
}

pub fn dry_fire() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.06) as usize;
    let mut seed = 0x0BADF00Du32;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let click = (2.0 * std::f32::consts::PI * 2600.0 * t).sin();
        let env = (t * 500.0).min(1.0) * (-t * 65.0).exp();
        out.push((click * 0.5 + lcg_noise(&mut seed) * 0.5) * env * 0.5);
    }
    make_sound(out)
}

/// Magazine release / draw / insert / bolt stages share one click generator
/// tuned by frequency and duration.
pub fn reload_click(stage: u8) -> StaticSoundData {
    let (dur, freq, noise_mix) = match stage {
        0 => (0.09, 900.0, 0.55),  // release
        1 => (0.12, 1500.0, 0.35), // draw magazine
        2 => (0.14, 620.0, 0.25),  // insert magazine
        _ => (0.2, 1100.0, 0.4),   // pull bolt
    };
    let n = (SAMPLE_RATE as f32 * dur) as usize;
    let mut seed = 0xC0FFEE00u32 ^ (stage as u32 * 7919);
    let mut out = Vec::with_capacity(n);
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let tone = (2.0 * std::f32::consts::PI * freq * t).sin();
        lp += 0.3 * (lcg_noise(&mut seed) - lp);
        let env = (t * 420.0).min(1.0) * (-t * (34.0 - stage as f32 * 4.0)).exp();
        out.push(((tone * (1.0 - noise_mix) + lp * noise_mix) * env * 0.55).clamp(-0.9, 0.9));
    }
    make_sound(out)
}

pub fn med_wrap() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.5) as usize;
    let mut seed = 0xFEEDFACEu32;
    let mut out = Vec::with_capacity(n);
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        lp += 0.2 * (lcg_noise(&mut seed) - lp);
        let rustle = 0.6 + 0.4 * (t * 42.0).sin().abs();
        let env = (t * 12.0).min(1.0) * (-t * 3.2).exp();
        out.push(lp * rustle * env * 0.35);
    }
    make_sound(out)
}

pub fn splint_crack() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.3) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let creak = (2.0 * std::f32::consts::PI * (380.0 + t * 900.0) * t).sin();
        let snap = (2.0 * std::f32::consts::PI * 1700.0 * t).sin() * (-t * 55.0).exp();
        let env = (-t * 9.0).exp();
        out.push((creak * 0.35 + snap * 0.5) * env * 0.45);
    }
    make_sound(out)
}

/// High-pitched ringing left behind by a helmet ricochet or a flashbang.
pub fn tinnitus() -> StaticSoundData {
    let dur = 3.0;
    let n = (SAMPLE_RATE as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let ring = (2.0 * std::f32::consts::PI * 3950.0 * t).sin() * 0.6
            + (2.0 * std::f32::consts::PI * 6100.0 * t).sin() * 0.4;
        let env = (t * 5.0).min(1.0) * (-t * 0.8).exp();
        out.push(ring * env * 0.22);
    }
    make_sound(out)
}

/// Compact, higher-pitched SMG report so an MP9 never sounds like an AK.
pub fn smg_shot() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.22) as usize;
    let mut seed = 0x51B0B0B5u32;
    let mut out = Vec::with_capacity(n);
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let crack = (2.0 * std::f32::consts::PI * 190.0 * t * (-t * 38.0).exp()).sin();
        lp += 0.55 * (lcg_noise(&mut seed) - lp);
        let env = (-t * 24.0).exp();
        out.push(((crack * 0.5 + lp * 0.7) * env * 0.75).clamp(-0.95, 0.95));
    }
    make_sound(out)
}

/// Wide, low shotgun boom with a short tail.
pub fn shotgun_shot() -> StaticSoundData {
    let n = (SAMPLE_RATE as f32 * 0.5) as usize;
    let mut seed = 0x5407_8F5Bu32;
    let mut out = Vec::with_capacity(n);
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / SAMPLE_RATE as f32;
        let boom = (2.0 * std::f32::consts::PI * 80.0 * t * (-t * 12.0).exp()).sin();
        lp += 0.10 * (lcg_noise(&mut seed) - lp);
        let env = (-t * 7.0).exp();
        out.push(((boom * 0.9 + lp * 0.8) * env * 0.85).clamp(-0.98, 0.98));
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
