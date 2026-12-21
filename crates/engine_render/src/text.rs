//! Scalable HUD text: an SIL-OFL Sansation face for Latin plus a per-codepoint
//! fallback to the platform CJK font, rasterised on demand into a shared R8
//! glyph atlas.
//!
//! The v0.2.1 HUD drew every character from a hard-coded 5x7 bitmap font, so
//! text could not follow the resolution-derived UI scale and could never show
//! CJK. This module keeps the bitmap table only as a last-resort safety net
//! (see `Hud2d::push_text`) and replaces the normal path with real outlines.
//!
//! Fallback chain (first face that has a non-zero glyph id wins):
//! 1. Sansation Regular, bundled under `assets/fonts/sansation/` (OFL 1.1).
//! 2. The bundled Noto Sans CJK SC HUD subset, under `assets/fonts/hud_cjk/`
//!    (OFL 1.1): every Han character the minimap and HUD can draw, so street
//!    names render on a machine with no Chinese font installed.
//! 3. `GTCSA_CJK_FONT` when set, then the platform system CJK font:
//!    - macOS: STHeiti / Heiti SC, then PingFang;
//!    - Windows: Microsoft YaHei, then SimHei / SimSun;
//!    - Linux: Noto Sans CJK, then WenQuanYi / AR PL.
//! The platform face is an extension, not a requirement: it covers characters
//! outside the subset and is read from the system at runtime, never copied.
//! A codepoint that no face covers is reported once on stderr and
//! drawn as `?`, never as a silent tofu box.

use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont};
use std::collections::HashMap;
use std::path::PathBuf;

/// Sansation Regular (OFL 1.1), embedded so the Latin face is always present.
pub const LATIN_FONT_BYTES: &[u8] =
    include_bytes!("../../../assets/fonts/sansation/Sansation-Regular.ttf");
pub const LATIN_FONT_NAME: &str = "Sansation Regular";

/// Noto Sans CJK SC HUD subset (OFL 1.1), embedded so the Chinese UI renders
/// without a system font. Regenerate with `tools/make_hud_cjk_subset.py`.
pub const HUD_CJK_FONT_BYTES: &[u8] =
    include_bytes!("../../../assets/fonts/hud_cjk/NotoSansCJKsc-HUD-Subset.otf");
pub const HUD_CJK_FONT_NAME: &str = "Noto Sans CJK SC (HUD subset)";
pub const HUD_CJK_FONT_SOURCE: &str = "builtin:assets/fonts/hud_cjk/NotoSansCJKsc-HUD-Subset.otf";

/// Glyph atlas: single-channel R8 coverage. 2048x1024 = 2 MiB of VRAM.
pub const ATLAS_WIDTH: u32 = 2048;
pub const ATLAS_HEIGHT: u32 = 1024;
pub const ATLAS_BYTES: usize = ATLAS_WIDTH as usize * ATLAS_HEIGHT as usize;
/// One design-space text unit is ~1/10 em: the replaced 5x7 font had a 7-unit
/// cap height, close to Sansation's 0.7 em cap height, so `scale * 10` keeps
/// the old visual sizes.
pub const EM_PER_TEXT_UNIT: f32 = 10.0;
/// Minimum em size in physical pixels: below this, the 5x7-adjacent sizes are
/// no longer legible on a 720p output.
pub const MIN_EM_PX: f32 = 9.0;
const ATLAS_PAD: u32 = 1;

/// A loaded face in the fallback chain.
pub struct Face {
    pub name: String,
    pub source: String,
    /// Position 0 is the bundled Latin face; any other index is a fallback.
    pub latin: bool,
    font: FontVec,
}

impl Face {
    fn load(name: &str, source: impl Into<String>, bytes: Vec<u8>, latin: bool) -> Option<Self> {
        // TTC collections need an explicit face index; plain TTF/OTF reject it
        // and fall back to the index-free constructor.
        let source = source.into();
        let font = FontVec::try_from_vec_and_index(bytes.clone(), 0)
            .or_else(|_| FontVec::try_from_vec(bytes))
            .ok()?;
        Some(Self {
            name: name.to_string(),
            source,
            latin,
            font,
        })
    }

    fn glyph_id(&self, c: char) -> GlyphId {
        self.font.glyph_id(c)
    }

    /// Distance from the top of the em box to the baseline, in pixels.
    pub fn ascent(&self, px: f32) -> f32 {
        self.font.as_scaled(PxScale::from(px)).ascent()
    }

    pub fn advance(&self, id: GlyphId, px: f32) -> f32 {
        self.font.as_scaled(PxScale::from(px)).h_advance(id)
    }

    fn rasterize(&self, id: GlyphId, px: f32) -> Option<RasterGlyph> {
        let scaled = self.font.as_scaled(PxScale::from(px));
        let advance = scaled.h_advance(id);
        let glyph = id.with_scale_and_position(PxScale::from(px), ab_glyph::point(0.0, 0.0));
        let Some(outline) = scaled.outline_glyph(glyph) else {
            return Some(RasterGlyph {
                width: 0,
                height: 0,
                left: 0,
                top: 0,
                advance,
                coverage: Vec::new(),
            });
        };
        let bounds = outline.px_bounds();
        let left = bounds.min.x.floor();
        let top = bounds.min.y.floor();
        let width = (bounds.max.x.ceil() - left).max(0.0) as u32;
        let height = (bounds.max.y.ceil() - top).max(0.0) as u32;
        let mut coverage = vec![0u8; width as usize * height as usize];
        outline.draw(|x, y, value| {
            if x < width && y < height {
                coverage[(y * width + x) as usize] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        Some(RasterGlyph {
            width,
            height,
            left: left as i32,
            top: top as i32,
            advance,
            coverage,
        })
    }
}

/// One rasterised glyph in pixels, relative to the pen position on the baseline.
#[derive(Clone, Debug)]
pub struct RasterGlyph {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub advance: f32,
    pub coverage: Vec<u8>,
}

/// Per-codepoint font fallback with missing-glyph reporting.
pub struct FontStack {
    faces: Vec<Face>,
    /// Codepoints that no face covers, reported once each.
    missing: HashMap<char, u32>,
    missing_total: u32,
    noted_no_cjk: bool,
}

impl FontStack {
    /// Loads Sansation, the bundled HUD CJK subset and the best platform CJK
    /// fallback available.
    pub fn load() -> Self {
        let mut stack = Self {
            faces: Vec::new(),
            missing: HashMap::new(),
            missing_total: 0,
            noted_no_cjk: false,
        };
        match Face::load(
            LATIN_FONT_NAME,
            "builtin:assets/fonts/sansation/Sansation-Regular.ttf",
            LATIN_FONT_BYTES.to_vec(),
            true,
        ) {
            Some(face) => stack.faces.push(face),
            None => eprintln!(
                "[font] ERROR embedded Sansation failed to parse; falling back to the 5x7 bitmap font"
            ),
        }
        // The bundled subset is what makes the Chinese HUD independent of the
        // host: it covers every Han character the minimap and HUD draw.
        match Face::load(
            HUD_CJK_FONT_NAME,
            HUD_CJK_FONT_SOURCE,
            HUD_CJK_FONT_BYTES.to_vec(),
            false,
        ) {
            Some(face) => stack.faces.push(face),
            None => eprintln!(
                "[font] ERROR embedded HUD CJK subset failed to parse; \
                 Chinese text needs a system CJK face"
            ),
        }
        stack.load_cjk_fallback();
        stack
    }

    /// Sansation only. Used by tests that must not depend on the host fonts and
    /// by the missing-glyph path when no CJK font is installed.
    pub fn latin_only() -> Self {
        let mut stack = Self {
            faces: Vec::new(),
            missing: HashMap::new(),
            missing_total: 0,
            noted_no_cjk: false,
        };
        if let Some(face) = Face::load(
            LATIN_FONT_NAME,
            "builtin:Sansation-Regular.ttf",
            LATIN_FONT_BYTES.to_vec(),
            true,
        ) {
            stack.faces.push(face);
        }
        stack
    }

    fn load_cjk_fallback(&mut self) {
        for path in cjk_candidates() {
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("system CJK");
            let Some(face) = Face::load(name, format!("system:{}", path.display()), bytes, false)
            else {
                continue;
            };
            // Only accept faces that actually cover a common Han codepoint.
            if face.glyph_id('香').0 == 0 {
                continue;
            }
            println!("[font] CJK fallback: {} ({})", face.name, face.source);
            self.faces.push(face);
            return;
        }
        self.noted_no_cjk = true;
        eprintln!(
            "[font] WARN no CJK fallback font found (set GTCSA_CJK_FONT to a .ttf/.otf/.ttc path); \
             CJK codepoints will be reported as missing and drawn as '?'"
        );
    }

    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    pub fn has_cjk_fallback(&self) -> bool {
        self.faces.iter().any(|face| !face.latin)
    }

    /// Human-readable stack description for `--font-diag` and logs.
    pub fn describe(&self) -> String {
        let mut out = String::new();
        for (index, face) in self.faces.iter().enumerate() {
            out.push_str(&format!(
                "#{index} {} [{}] {}\n",
                face.name,
                if face.latin { "latin" } else { "fallback" },
                face.source
            ));
        }
        if self.noted_no_cjk {
            out.push_str("no system CJK face found; missing CJK glyphs are reported\n");
        }
        out
    }

    pub fn missing_glyphs(&self) -> u32 {
        self.missing_total
    }

    /// Distinct missing codepoints, sorted, for diagnostics.
    pub fn missing_list(&self) -> Vec<char> {
        let mut list: Vec<char> = self.missing.keys().copied().collect();
        list.sort_unstable();
        list
    }

    pub fn missing_count(&self, c: char) -> u32 {
        self.missing.get(&c).copied().unwrap_or(0)
    }

    /// First face in the chain that covers `c`.
    pub fn resolve(&mut self, c: char) -> Option<(usize, GlyphId)> {
        for (index, face) in self.faces.iter().enumerate() {
            let id = face.glyph_id(c);
            if id.0 != 0 {
                return Some((index, id));
            }
        }
        self.note_missing(c);
        None
    }

    /// Replacement glyph (`?`) from the Latin face; falls back to the first
    /// face when Sansation is unavailable.
    pub fn replacement(&self, px: f32) -> Option<(usize, GlyphId, f32)> {
        for (index, face) in self.faces.iter().enumerate() {
            let id = face.glyph_id('?');
            if id.0 != 0 {
                return Some((index, id, face.advance(id, px)));
            }
        }
        None
    }

    pub fn note_missing(&mut self, c: char) {
        let count = self.missing.entry(c).or_insert(0);
        if *count == 0 {
            self.missing_total += 1;
            eprintln!(
                "[font] missing glyph U+{:04X} '{}' - no face in the stack covers it",
                c as u32, c
            );
        }
        *count += 1;
    }

    /// Advance width of one codepoint at `px`, using the replacement glyph for
    /// uncovered codepoints so right-aligned text still lands inside its panel.
    pub fn advance_for(&mut self, c: char, px: f32) -> f32 {
        if let Some((index, id)) = self.resolve(c) {
            return self.faces[index].advance(id, px);
        }
        self.replacement(px)
            .map_or(px * 0.5, |(_, _, advance)| advance)
    }

    pub fn measure(&mut self, text: &str, px: f32) -> f32 {
        text.chars().map(|c| self.advance_for(c, px)).sum()
    }

    pub fn ascent(&self, face: usize, px: f32) -> f32 {
        self.faces
            .get(face)
            .map_or(px * 0.8, |face| face.ascent(px))
    }

    /// Rasterises the first face that covers `c`; returns the face index too.
    pub fn rasterize(&mut self, c: char, px: f32) -> Option<(usize, RasterGlyph)> {
        let (index, id) = self.resolve(c)?;
        self.faces[index].rasterize(id, px).map(|g| (index, g))
    }
}

/// Platform CJK font candidates, preferred first.
fn cjk_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(custom) = std::env::var("GTCSA_CJK_FONT") {
        if !custom.trim().is_empty() {
            paths.push(PathBuf::from(custom));
        }
    }
    #[cfg(target_os = "macos")]
    {
        for path in [
            "/System/Library/Fonts/STHeiti Medium.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/System/Library/Fonts/Supplemental/STHeiti Medium.ttc",
            "/System/Library/Fonts/Supplemental/Heiti SC.ttf",
            "/System/Library/Fonts/PingFang.ttc",
        ] {
            paths.push(PathBuf::from(path));
        }
    }
    #[cfg(target_os = "windows")]
    {
        for path in [
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\msyhbd.ttc",
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\simsun.ttc",
        ] {
            paths.push(PathBuf::from(path));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for path in [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
            "/usr/share/fonts/truetype/noto/NotoSansCJKsc-Regular.otf",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            "/usr/share/fonts/truetype/arphic/uming.ttc",
        ] {
            paths.push(PathBuf::from(path));
        }
    }
    paths
}

/// Cache key: face + glyph + integer pixel size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    face: u8,
    glyph: u16,
    px: u16,
}

/// A packed glyph inside the atlas.
#[derive(Clone, Copy, Debug)]
pub struct AtlasSlot {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub advance: f32,
}

impl AtlasSlot {
    pub fn uv(&self) -> [f32; 4] {
        let w = ATLAS_WIDTH as f32;
        let h = ATLAS_HEIGHT as f32;
        [
            self.x as f32 / w,
            self.y as f32 / h,
            (self.x + self.width) as f32 / w,
            (self.y + self.height) as f32 / h,
        ]
    }
}

#[derive(Clone, Copy)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

/// CPU side of the glyph atlas: a shelf packer over an R8 coverage buffer.
pub struct AtlasCpu {
    pub pixels: Vec<u8>,
    shelves: Vec<Shelf>,
    next_y: u32,
    pub glyphs: HashMap<GlyphKey, AtlasSlot>,
    pub used_px: u32,
    pub overflow: u32,
}

impl AtlasCpu {
    pub fn new() -> Self {
        let mut pixels = vec![0u8; ATLAS_BYTES];
        // 2x2 solid white block at the origin: UV for untextured rectangles.
        for y in 0..2 {
            for x in 0..2 {
                pixels[y * ATLAS_WIDTH as usize + x] = 255;
            }
        }
        Self {
            pixels,
            shelves: Vec::new(),
            next_y: 2 + ATLAS_PAD,
            glyphs: HashMap::new(),
            used_px: 0,
            overflow: 0,
        }
    }

    pub fn white_uv(&self) -> [f32; 4] {
        let u = 0.5 / ATLAS_WIDTH as f32;
        let v = 0.5 / ATLAS_HEIGHT as f32;
        [u, v, u, v]
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    /// Reserves a padded rectangle, or `None` when the atlas is full.
    fn alloc(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        if width == 0 || height == 0 {
            return Some((0, 0));
        }
        if width + ATLAS_PAD > ATLAS_WIDTH {
            return None;
        }
        for shelf in self.shelves.iter_mut() {
            if height <= shelf.height && shelf.cursor_x + width + ATLAS_PAD <= ATLAS_WIDTH {
                let x = shelf.cursor_x;
                shelf.cursor_x += width + ATLAS_PAD;
                self.used_px += width * height;
                return Some((x, shelf.y));
            }
        }
        if self.next_y + height + ATLAS_PAD > ATLAS_HEIGHT {
            return None;
        }
        let shelf = Shelf {
            y: self.next_y,
            height,
            cursor_x: width + ATLAS_PAD,
        };
        let y = shelf.y;
        self.shelves.push(shelf);
        self.next_y += height + ATLAS_PAD;
        self.used_px += width * height;
        Some((0, y))
    }

    pub fn insert(&mut self, key: GlyphKey, raster: &RasterGlyph) -> Option<AtlasSlot> {
        if raster.width == 0 || raster.height == 0 {
            let slot = AtlasSlot {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                left: 0,
                top: 0,
                advance: raster.advance,
            };
            self.glyphs.insert(key, slot);
            return Some(slot);
        }
        let Some((x, y)) = self.alloc(raster.width, raster.height) else {
            self.overflow += 1;
            return None;
        };
        for row in 0..raster.height {
            let src = (row * raster.width) as usize;
            let dst = ((y + row) * ATLAS_WIDTH + x) as usize;
            self.pixels[dst..dst + raster.width as usize]
                .copy_from_slice(&raster.coverage[src..src + raster.width as usize]);
        }
        let slot = AtlasSlot {
            x,
            y,
            width: raster.width,
            height: raster.height,
            left: raster.left,
            top: raster.top,
            advance: raster.advance,
        };
        self.glyphs.insert(key, slot);
        Some(slot)
    }

    /// Packs a bare coverage block (used by the unit tests).
    #[cfg(test)]
    pub fn pack_test_block(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        self.alloc(width, height)
    }
}

/// A glyph that has been packed and is ready to be referenced by a quad.
#[derive(Clone, Copy, Debug)]
pub struct GlyphQuad {
    pub uv: [f32; 4],
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub top: f32,
    pub advance: f32,
}

/// CPU/GPU atlas plus the font stack. Rasterisation happens during HUD build;
/// `flush` uploads any new glyph rows once per frame.
pub struct TextAtlas {
    pub font: FontStack,
    pub atlas: AtlasCpu,
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pending: Vec<(u32, u32, u32, u32, Vec<u8>)>,
}

impl TextAtlas {
    pub fn new(ctx: &crate::RenderContext) -> Self {
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hud_glyph_atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_WIDTH,
                height: ATLAS_HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // Nearest + pixel-snapped quads == 1:1 coverage, no blurred glyphs.
        let sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("hud_glyph_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let atlas = AtlasCpu::new();
        // White block must exist before the first frame samples untextured rects.
        let mut pending = Vec::new();
        pending.push((0, 0, 2, 2, vec![255u8; 4]));
        Self {
            font: FontStack::load(),
            atlas,
            texture,
            view,
            sampler,
            pending,
        }
    }

    pub fn white_uv(&self) -> [f32; 4] {
        self.atlas.white_uv()
    }

    /// Returns the cached glyph, rasterising and queuing an upload on miss.
    pub fn glyph(&mut self, c: char, px: f32) -> Option<GlyphQuad> {
        let px = px.max(MIN_EM_PX).round() as u32;
        let px = px.clamp(MIN_EM_PX as u32, 256);
        let Some((face, id)) = self.font.resolve(c) else {
            // Replaced by '?' by the caller; nothing to rasterise.
            return None;
        };
        let key = GlyphKey {
            face: face as u8,
            glyph: id.0,
            px: px as u16,
        };
        if let Some(slot) = self.atlas.glyphs.get(&key) {
            return Some(Self::quad(*slot));
        }
        let (_, raster) = self.font.rasterize(c, px as f32)?;
        let Some(slot) = self.atlas.insert(key, &raster) else {
            eprintln!(
                "[font] atlas full after {} glyphs; '{}' (U+{:04X}) skipped",
                self.atlas.glyph_count(),
                c,
                c as u32
            );
            return None;
        };
        if slot.width > 0 && slot.height > 0 {
            self.pending.push((
                slot.x,
                slot.y,
                slot.width,
                slot.height,
                raster.coverage.clone(),
            ));
        }
        Some(Self::quad(slot))
    }

    /// Glyph for a codepoint the stack does not cover: draw `?` but keep the
    /// advance of the missing character so layout stays predictable.
    pub fn replacement_glyph(&mut self, c: char, px: f32) -> Option<GlyphQuad> {
        let px = px.max(MIN_EM_PX).round() as u32;
        let px = px.clamp(MIN_EM_PX as u32, 256);
        let (face, id, _) = self.font.replacement(px as f32)?;
        let key = GlyphKey {
            face: face as u8,
            glyph: id.0,
            px: px as u16,
        };
        if let Some(slot) = self.atlas.glyphs.get(&key) {
            return Some(Self::quad(*slot));
        }
        let (_, raster) = self.font.rasterize('?', px as f32)?;
        let mut slot = self.atlas.insert(key, &raster)?;
        if slot.width > 0 && slot.height > 0 {
            self.pending
                .push((slot.x, slot.y, slot.width, slot.height, raster.coverage));
        }
        // Keep the original codepoint's advance so right-aligned text does not
        // shift when a glyph is missing.
        slot.advance = self.font.advance_for(c, px as f32);
        Some(Self::quad(slot))
    }

    fn quad(slot: AtlasSlot) -> GlyphQuad {
        GlyphQuad {
            uv: slot.uv(),
            width: slot.width as f32,
            height: slot.height as f32,
            left: slot.left as f32,
            top: slot.top as f32,
            advance: slot.advance,
        }
    }

    pub fn measure(&mut self, text: &str, px: f32) -> f32 {
        self.font.measure(text, px.max(MIN_EM_PX).round())
    }

    pub fn ascent(&self, px: f32, face: usize) -> f32 {
        self.font.ascent(face, px.max(MIN_EM_PX).round())
    }

    /// Uploads queued glyph coverage rows. Called once from `Hud2d::render`.
    pub fn flush(&mut self, queue: &wgpu::Queue) {
        for (x, y, width, height, data) in self.pending.drain(..) {
            // wgpu validates `bytes_per_row` against the 256-byte copy
            // alignment for multi-row uploads.
            let padded_row = if height > 1 {
                width.div_ceil(256) * 256
            } else {
                width
            };
            let mut padded = data;
            if padded_row != width {
                let mut rows = Vec::with_capacity((padded_row * height) as usize);
                for row in 0..height {
                    let start = (row * width) as usize;
                    rows.extend_from_slice(&padded[start..start + width as usize]);
                    rows.resize(rows.len() + (padded_row - width) as usize, 0);
                }
                padded = rows;
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &padded,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    /// `--font-diag` payload: stack, atlas occupancy and missing codepoints.
    pub fn report(&self) -> String {
        let missing = self.font.missing_list();
        let missing_txt = if missing.is_empty() {
            String::from("none")
        } else {
            missing
                .iter()
                .map(|c| format!("U+{:04X}", *c as u32))
                .collect::<Vec<_>>()
                .join(" ")
        };
        format!(
            "faces={} cjk_fallback={} atlas={}x{} ({:.1} MiB) glyphs={} used={:.1}% overflow={} missing={} [{}]\n{}",
            self.font.face_count(),
            self.font.has_cjk_fallback(),
            ATLAS_WIDTH,
            ATLAS_HEIGHT,
            ATLAS_BYTES as f32 / (1024.0 * 1024.0),
            self.atlas.glyph_count(),
            self.atlas.used_px as f32 * 100.0 / ATLAS_BYTES as f32,
            self.atlas.overflow,
            self.font.missing_glyphs(),
            missing_txt,
            self.font.describe(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_sansation_covers_latin_and_punctuation() {
        let mut stack = FontStack::latin_only();
        assert_eq!(stack.face_count(), 1, "Sansation must always parse");
        for c in "GTCSA0123456789$%[]-+.:/!? ABCDEFGHIJKLMNOPQRSTUVWXYZ"
            .chars()
            .filter(|c| *c != ' ')
        {
            assert!(
                stack.resolve(c).is_some(),
                "Sansation is missing {c:?} (U+{:04X})",
                c as u32
            );
        }
        assert_eq!(stack.missing_glyphs(), 0);
    }

    #[test]
    fn missing_cjk_is_reported_once_and_drawn_as_question_mark() {
        let mut stack = FontStack::latin_only();
        assert!(stack.resolve('香').is_none());
        assert!(stack.resolve('港').is_none());
        assert!(stack.resolve('香').is_none());
        assert_eq!(stack.missing_glyphs(), 2, "one report per codepoint");
        assert_eq!(stack.missing_count('香'), 2);
        assert!(stack.replacement(12.0).is_some(), "fallback '?' exists");
        // The measured advance of an uncovered codepoint is the '?' width.
        let q = stack.replacement(12.0).unwrap().2;
        assert!((stack.advance_for('香', 12.0) - q).abs() < 0.01);
    }

    #[test]
    fn system_cjk_fallback_resolves_han_when_installed() {
        let mut stack = FontStack::load();
        if !stack.has_cjk_fallback() {
            eprintln!("[test] no system CJK font; skipping Han coverage assertion");
            return;
        }
        let (face, _) = stack.resolve('香').expect("CJK fallback must cover 香");
        assert!(
            face >= 1,
            "Han must come from a fallback face, not Sansation"
        );
        let (_, raster) = stack.rasterize('香', 32.0).expect("rasterise 香");
        assert!(raster.width > 0 && raster.height > 0);
        assert!(raster.coverage.iter().any(|v| *v > 0));
    }

    #[test]
    fn atlas_packing_stays_inside_the_texture() {
        let mut atlas = AtlasCpu::new();
        let mut placed = 0;
        while let Some((x, y)) = atlas.pack_test_block(32, 32) {
            assert!(x + 32 <= ATLAS_WIDTH);
            assert!(y + 32 <= ATLAS_HEIGHT);
            placed += 1;
            assert!(placed < 4096, "atlas packer must not loop forever");
        }
        assert!(placed > 500, "2048x1024 holds at least 500 32px cells");
        assert!(atlas.used_px <= ATLAS_BYTES as u32);
    }

    #[test]
    fn atlas_uvs_are_normalised() {
        let mut atlas = AtlasCpu::new();
        let white = atlas.white_uv();
        assert!(white.iter().all(|v| (0.0..=1.0).contains(v)));
        let (x, y) = atlas.pack_test_block(8, 8).unwrap();
        let slot = AtlasSlot {
            x,
            y,
            width: 8,
            height: 8,
            left: 0,
            top: 0,
            advance: 8.0,
        };
        assert!(slot.uv().iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn text_measure_is_proportional_across_pixel_sizes() {
        let mut stack = FontStack::latin_only();
        let small = stack.measure("GTCSA 香港", 10.0);
        let large = stack.measure("GTCSA 香港", 20.0);
        assert!(small > 0.0);
        assert!(
            (large / small - 2.0).abs() < 0.05,
            "advances scale linearly"
        );
    }
}
