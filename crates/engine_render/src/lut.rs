//! v0.3.1 WS-P3D: 3D colour LUT grade assets + GPU upload.
//!
//! Four 32^3 display-encoded LUTs (`day`, `sunset`, `night`, `rain`) are baked
//! by `tools/bake_luts.py` into `assets/textures/lut/gtcsa_luts.png`: a
//! 1024x128 RGBA8 strip of four 1024x32 bands. Within one band:
//!
//! * `x = slice * N + r` (`slice` = blue index 0..N-1, `r` = red index 0..N-1),
//! * `y = band * N + g` (`g` = green index 0..N-1).
//!
//! The PNG and its metadata JSON are embedded with `include_bytes!` /
//! `include_str!`, so the LUTs ship with the binary and never depend on the
//! working directory. [`LutTexture`] decodes and uploads the strip as an
//! `Rgba8Unorm` 1024x128 texture (512 KB VRAM = 128 KB per 32^3 RGBA8 LUT) for the grade pass;
//! `post_grade.wgsl` does the two-slice trilinear lookup (`sample_lut`).
//!
//! Every LUT bakes the pinned `GRADE_SATURATION` (0.94) into its curve, so the
//! parametric `GradeLook` grade is the fallback when `LutParams::enabled` is
//! false and the LUT replaces it 1:1 when `strength == 1` (mixed at
//! intermediate strengths).

use crate::features::LutParams;
use serde::Deserialize;

/// LUT edge length (32^3 entries per look).
pub const LUT_SIZE: u32 = 32;
/// Number of baked LUTs in the strip.
pub const LUT_COUNT: u32 = 4;
/// LUT names in strip band order; `lut_index` is the position in this table.
pub const LUT_NAMES: [&str; 4] = ["day", "sunset", "night", "rain"];
pub const LUT_INDEX_DAY: u32 = 0;
pub const LUT_INDEX_SUNSET: u32 = 1;
pub const LUT_INDEX_NIGHT: u32 = 2;
pub const LUT_INDEX_RAIN: u32 = 3;
/// Strip dimensions (width = N*N, height = N*LUT_COUNT).
pub const LUT_STRIP_WIDTH: u32 = LUT_SIZE * LUT_SIZE;
pub const LUT_STRIP_HEIGHT: u32 = LUT_SIZE * LUT_COUNT;
/// Metadata JSON embedded next to the PNG.
pub const LUT_METADATA_JSON: &str = include_str!("../../../assets/textures/lut/luts.json");
/// Baked LUT strip PNG bytes.
pub const LUT_PNG_BYTES: &[u8] = include_bytes!("../../../assets/textures/lut/gtcsa_luts.png");

/// Parsed `luts.json` metadata.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct LutMetadata {
    pub version: u32,
    pub size: u32,
    pub count: u32,
    pub names: Vec<String>,
    pub file: String,
    pub layout: String,
    pub strip_width: u32,
    pub strip_height: u32,
    pub format: String,
    pub display_gamma: f32,
    pub saturation_pin: f32,
    #[serde(default)]
    pub saturation_note: String,
}

impl LutMetadata {
    /// Parses the embedded metadata JSON.
    pub fn parse() -> Result<Self, String> {
        serde_json::from_str(LUT_METADATA_JSON).map_err(|e| format!("luts.json parse: {e}"))
    }

    /// Checks the metadata against the compiled-in constants and the PNG size.
    pub fn validate(&self, decoded_width: u32, decoded_height: u32) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("unexpected LUT metadata version {}", self.version));
        }
        if self.size != LUT_SIZE {
            return Err(format!("LUT size {} != {LUT_SIZE}", self.size));
        }
        if self.count != LUT_COUNT {
            return Err(format!("LUT count {} != {LUT_COUNT}", self.count));
        }
        if self.names.len() != LUT_COUNT as usize {
            return Err(format!("LUT names len {} != {LUT_COUNT}", self.names.len()));
        }
        for (i, name) in LUT_NAMES.iter().enumerate() {
            if self.names[i] != *name {
                return Err(format!("LUT name[{i}] = {} != {name}", self.names[i]));
            }
        }
        if self.layout != "strip_horizontal" {
            return Err(format!("unsupported LUT layout {}", self.layout));
        }
        if self.format != "rgba8unorm" {
            return Err(format!("unsupported LUT format {}", self.format));
        }
        if self.strip_width != decoded_width || self.strip_height != decoded_height {
            return Err(format!(
                "LUT strip {}x{} != decoded PNG {}x{}",
                self.strip_width, self.strip_height, decoded_width, decoded_height
            ));
        }
        if self.strip_width != LUT_SIZE * LUT_SIZE || self.strip_height != LUT_SIZE * LUT_COUNT {
            return Err(format!(
                "LUT strip {}x{} != expected {}x{}",
                self.strip_width, self.strip_height, LUT_STRIP_WIDTH, LUT_STRIP_HEIGHT
            ));
        }
        Ok(())
    }
}

/// Parses and validates the embedded metadata (without decoding the PNG).
pub fn lut_metadata() -> Result<LutMetadata, String> {
    let meta = LutMetadata::parse()?;
    meta.validate(LUT_STRIP_WIDTH, LUT_STRIP_HEIGHT)?;
    Ok(meta)
}

/// Decodes the embedded LUT strip PNG into RGBA8 bytes + dimensions.
pub fn decode_lut_rgba() -> Result<(Vec<u8>, u32, u32), String> {
    let img = image::load_from_memory(LUT_PNG_BYTES)
        .map_err(|e| format!("LUT PNG decode failed: {e}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    Ok((img.into_raw(), w, h))
}

/// Picks the LUT band for a scene hour using the same day/dusk/night weights
/// as `post::grade_preset_label` (13 h -> day, 17.8 h -> sunset, 1 h -> night).
pub fn lut_index_for_hour(hour: f32) -> u32 {
    let (day_w, dusk_w, night_w) = crate::weather::time_of_day_weights(hour);
    if dusk_w >= day_w && dusk_w >= night_w {
        LUT_INDEX_SUNSET
    } else if day_w >= night_w {
        LUT_INDEX_DAY
    } else {
        LUT_INDEX_NIGHT
    }
}

/// Rain / monsoon override: selects the `rain` band regardless of hour.
pub fn lut_index_for_weather(hour: f32, rain: bool) -> u32 {
    if rain {
        LUT_INDEX_RAIN
    } else {
        lut_index_for_hour(hour)
    }
}

/// Builds enabled [`LutParams`] for a scene hour (and optional rain regime).
pub fn lut_params_for_hour(hour: f32, rain: bool, strength: f32) -> LutParams {
    LutParams {
        enabled: true,
        strength,
        lut_index: lut_index_for_weather(hour, rain),
    }
    .sanitized()
}

/// CPU reference of the shader's two-slice trilinear LUT lookup. Used by unit
/// tests and to document the strip layout; `rgba` is the decoded RGBA8 strip.
pub fn sample_lut_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    lut_index: u32,
    rgb: [f32; 3],
) -> [f32; 3] {
    let n = LUT_SIZE;
    let idx = lut_index.min(LUT_COUNT - 1);
    let fin = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let c = [fin(rgb[0]), fin(rgb[1]), fin(rgb[2])];
    let x = c[0] * (n as f32 - 1.0);
    let y = c[1] * (n as f32 - 1.0);
    let z = c[2] * (n as f32 - 1.0);
    let z0 = z.floor() as u32;
    let z1 = (z0 + 1).min(n - 1);
    let fz = z - z0 as f32;

    let fetch = |s: u32, r: f32, g: f32| -> [f32; 3] {
        // Bilinear in r (along x within the slice) and g (along y).
        let r0 = r.floor().min((n - 1) as f32);
        let r1 = (r0 + 1.0).min((n - 1) as f32);
        let fr = r - r0;
        let g0 = g.floor().min((n - 1) as f32);
        let g1 = (g0 + 1.0).min((n - 1) as f32);
        let fg = g - g0;
        let texel = |rr: f32, gg: f32| -> [f32; 3] {
            let px = s * n + rr as u32;
            let py = idx * n + gg as u32;
            let o = ((py * width + px) * 4) as usize;
            [
                rgba[o] as f32 / 255.0,
                rgba[o + 1] as f32 / 255.0,
                rgba[o + 2] as f32 / 255.0,
            ]
        };
        let c00 = texel(r0, g0);
        let c10 = texel(r1, g0);
        let c01 = texel(r0, g1);
        let c11 = texel(r1, g1);
        let mut out = [0.0f32; 3];
        for k in 0..3 {
            let a = c00[k] + (c10[k] - c00[k]) * fr;
            let b = c01[k] + (c11[k] - c01[k]) * fr;
            out[k] = a + (b - a) * fg;
        }
        out
    };
    let _ = height;
    let lo = fetch(z0, x, y);
    let hi = fetch(z1, x, y);
    [
        lo[0] + (hi[0] - lo[0]) * fz,
        lo[1] + (hi[1] - lo[1]) * fz,
        lo[2] + (hi[2] - lo[2]) * fz,
    ]
}

/// Uploaded LUT strip + linear sampler, owned by [`crate::post::PostSystem`].
pub struct LutTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
}

impl LutTexture {
    /// Decodes the embedded LUT strip and uploads it as `Rgba8Unorm` (512 KB).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let (rgba, w, h) = decode_lut_rgba().unwrap_or_else(|e| panic!("{e}"));
        debug_assert_eq!((w, h), (LUT_STRIP_WIDTH, LUT_STRIP_HEIGHT));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("post_lut_strip"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post_lut_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        Self {
            texture,
            view,
            sampler,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_parses_and_matches_the_baked_strip() {
        let meta = lut_metadata().expect("embedded luts.json must validate");
        assert_eq!(meta.version, 1);
        assert_eq!(meta.size, 32);
        assert_eq!(meta.count, 4);
        assert_eq!(meta.names, vec!["day", "sunset", "night", "rain"]);
        assert_eq!(meta.strip_width, 1024);
        assert_eq!(meta.strip_height, 128);
        assert_eq!(meta.layout, "strip_horizontal");
        assert_eq!(meta.format, "rgba8unorm");
        assert!((meta.saturation_pin - crate::post::GRADE_SATURATION).abs() < 1e-6);
        assert_eq!(meta.file, "gtcsa_luts.png");
    }

    #[test]
    fn png_decodes_to_expected_size_and_texel_count() {
        let (rgba, w, h) = decode_lut_rgba().expect("embedded LUT PNG must decode");
        assert_eq!((w, h), (LUT_STRIP_WIDTH, LUT_STRIP_HEIGHT));
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        // 4 LUTs x 32^3 entries, each with an opaque alpha byte.
        let texels = w * h;
        assert_eq!(texels, LUT_COUNT * LUT_SIZE * LUT_SIZE * LUT_SIZE);
        assert!(rgba.chunks_exact(4).all(|px| px[3] == 255));
        // The strip fits the 256-byte copy alignment per row (1024 * 4 bytes).
        assert_eq!((w * 4) % 256, 0);
        // VRAM footprint: 128 KB per 32^3 RGBA8 LUT, 512 KB for the strip.
        assert_eq!(texels * 4, 512 * 1024);
        assert_eq!(LUT_SIZE * LUT_SIZE * LUT_SIZE * 4, 128 * 1024);
    }

    #[test]
    fn lut_indices_follow_the_scene_hour() {
        assert_eq!(lut_index_for_hour(13.0), LUT_INDEX_DAY);
        assert_eq!(lut_index_for_hour(17.8), LUT_INDEX_SUNSET);
        assert_eq!(lut_index_for_hour(1.0), LUT_INDEX_NIGHT);
        assert_eq!(lut_index_for_weather(13.0, true), LUT_INDEX_RAIN);
        assert_eq!(lut_index_for_weather(17.8, false), LUT_INDEX_SUNSET);
        let p = lut_params_for_hour(17.8, false, 0.8);
        assert!(p.enabled);
        assert_eq!(p.lut_index, LUT_INDEX_SUNSET);
        assert!((p.strength - 0.8).abs() < 1e-6);
        assert_eq!(lut_params_for_hour(17.8, true, 5.0).strength, 1.0);
        assert_eq!(lut_params_for_hour(f32::NAN, false, f32::NAN).strength, 1.0);
    }

    #[test]
    fn baked_luts_are_filmic_monotonic_and_bounded() {
        let (rgba, w, h) = decode_lut_rgba().unwrap();
        for band in 0..LUT_COUNT {
            // Black stays near black (toe lift only), white rolls off below 1.0
            // without hard-clipping, mid-grey stays around display mid.
            let black = sample_lut_rgba(&rgba, w, h, band, [0.0, 0.0, 0.0]);
            let white = sample_lut_rgba(&rgba, w, h, band, [1.0, 1.0, 1.0]);
            let mid = sample_lut_rgba(&rgba, w, h, band, [0.5, 0.5, 0.5]);
            for c in [black, white, mid] {
                for v in c {
                    assert!(v.is_finite() && (0.0..=1.0).contains(&v), "band {band}");
                }
            }
            assert!(
                black.iter().all(|&v| v < 0.04),
                "band {band} black {black:?}"
            );
            assert!(
                white.iter().all(|&v| v > 0.85 && v < 0.995),
                "band {band} white {white:?}"
            );
            assert!(
                mid.iter().all(|&v| (0.45..=0.60).contains(&v)),
                "band {band} mid {mid:?}"
            );

            // Grey ramp is monotonically increasing in luminance.
            let mut prev = -1.0f32;
            for i in 0..=16 {
                let g = i as f32 / 16.0;
                let c = sample_lut_rgba(&rgba, w, h, band, [g, g, g]);
                let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                assert!(
                    l >= prev - 1e-4,
                    "band {band} ramp not monotonic at {g}: {l} < {prev}"
                );
                prev = l;
            }
        }
        // Sunset splits warm highlights against cooler shadows.
        let sh = sample_lut_rgba(&rgba, w, h, LUT_INDEX_SUNSET, [0.08, 0.10, 0.16]);
        let hi = sample_lut_rgba(&rgba, w, h, LUT_INDEX_SUNSET, [0.85, 0.75, 0.60]);
        let sh_warmth = sh[0] - sh[2];
        let hi_warmth = hi[0] - hi[2];
        assert!(
            hi_warmth > sh_warmth,
            "sunset must warm highlights vs shadows"
        );
        // Rain is cooler than sunset on a neutral mid-grey.
        let rain = sample_lut_rgba(&rgba, w, h, LUT_INDEX_RAIN, [0.5, 0.5, 0.5]);
        let sun = sample_lut_rgba(&rgba, w, h, LUT_INDEX_SUNSET, [0.5, 0.5, 0.5]);
        assert!(rain[2] - rain[0] >= sun[2] - sun[0]);
    }

    #[test]
    fn lut_sample_is_stable_for_out_of_range_inputs() {
        let (rgba, w, h) = decode_lut_rgba().unwrap();
        let lo = sample_lut_rgba(&rgba, w, h, 0, [-5.0, -1.0, f32::NAN]);
        let hi = sample_lut_rgba(&rgba, w, h, 99, [5.0, 2.0, 1.5]);
        for c in [lo, hi] {
            for v in c {
                assert!(v.is_finite() && (0.0..=1.0).contains(&v));
            }
        }
    }
}
