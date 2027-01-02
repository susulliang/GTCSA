//! Chongqing wayfinding color, spacing, and typography tokens (v0.2.19).
//!
//! Design-token palette: several tokens are consumed only by the WCAG contrast
//! tests or reserved for upcoming HUD panels, so dead-code lints are allowed
//! module-wide.
#![allow(dead_code)]
//!
//! All color constants are final-display sRGB `[r, g, b, a]` swatches matching
//! the `Hud2d` 2D batch format.

/// Helper to set alpha on a swatch.
pub const fn with_alpha(c: [f32; 4], alpha: f32) -> [f32; 4] {
    [c[0], c[1], c[2], alpha]
}

/// `#101817` — Near-black green-neutral base ink / quiet scrim.
pub const INK: [f32; 4] = [0.063, 0.094, 0.090, 1.0];
/// `#182321` — Standard panel / dialog surface.
pub const PANEL: [f32; 4] = [0.094, 0.137, 0.129, 1.0];
/// `#202F2C` — Focused row / elevated surface.
pub const PANEL_ELEVATED: [f32; 4] = [0.125, 0.184, 0.173, 1.0];
/// `#2E413D` — Hairline / keyline divider.
pub const KEYLINE: [f32; 4] = [0.180, 0.255, 0.239, 1.0];

/// `#F4F0E7` — Warm porcelain primary text.
pub const TEXT_PRIMARY: [f32; 4] = [0.957, 0.941, 0.906, 1.0];
/// `#B9C6BF` — Secondary muted label / metadata text.
pub const TEXT_SECONDARY: [f32; 4] = [0.725, 0.776, 0.749, 1.0];

/// `#7EDBC0` — Soft jade focus mark / active selection rule.
pub const FOCUS_JADE: [f32; 4] = [0.494, 0.859, 0.753, 1.0];
/// `#EFB65C` — Amber destination / objective / caution accent.
pub const OBJECTIVE_AMBER: [f32; 4] = [0.937, 0.714, 0.361, 1.0];
/// `#FF8178` — Coral critical danger / invalid input / destructive confirm.
pub const CRITICAL_CORAL: [f32; 4] = [1.000, 0.506, 0.471, 1.0];

/// `#E7E2D5` — Warm paper background (full overview map only).
pub const PAPER_BG: [f32; 4] = [0.906, 0.886, 0.835, 1.0];
/// `#263431` — Dark ink for legible text & symbols on the paper map.
pub const PAPER_INK: [f32; 4] = [0.149, 0.204, 0.192, 1.0];

/// Reference-unit spacing scale (1920x1080 design space).
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;
pub const SPACE_2XL: f32 = 32.0;
pub const SPACE_3XL: f32 = 48.0;

/// Default interactive row height in reference units.
pub const ROW_HEIGHT: f32 = 44.0;
/// Single focus indicator thickness (reference units, snapped to physical px).
pub const FOCUS_RULE_W: f32 = 3.0;

/// Relative WCAG luminance of an sRGB swatch `[r, g, b, _]`.
pub fn relative_luminance(c: [f32; 4]) -> f32 {
    fn channel(x: f32) -> f32 {
        if x <= 0.03928 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
}

/// WCAG contrast ratio between two opaque sRGB swatches (`>= 1.0`).
pub fn contrast_ratio(a: [f32; 4], b: [f32; 4]) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn essential_text_swatches_pass_wcag_aa() {
        assert!(contrast_ratio(TEXT_PRIMARY, INK) >= 4.5);
        assert!(contrast_ratio(TEXT_PRIMARY, PANEL) >= 4.5);
        assert!(contrast_ratio(TEXT_PRIMARY, PANEL_ELEVATED) >= 4.5);
        assert!(contrast_ratio(TEXT_SECONDARY, PANEL) >= 4.5);
        assert!(contrast_ratio(FOCUS_JADE, PANEL) >= 4.5);
        assert!(contrast_ratio(OBJECTIVE_AMBER, PANEL) >= 4.5);
        assert!(contrast_ratio(CRITICAL_CORAL, PANEL) >= 4.5);
        assert!(contrast_ratio(PAPER_INK, PAPER_BG) >= 4.5);
    }
}
