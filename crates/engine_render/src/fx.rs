use glam::Vec3;

/// Night-ops visual overlay applied in the composite pass. `Nvg` fakes a green
/// image-intensifier tube (gain + phosphor + scanlines), `Thermal` maps scene
/// luminance onto a heat ramp. Both are display-space approximations: they need no
/// second scene render and no extra G-buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Normal,
    Nvg,
    Thermal,
}

impl ViewMode {
    /// Value uploaded in `FrameUniforms.post_params.w`.
    pub fn code(self) -> f32 {
        match self {
            Self::Normal => 0.0,
            Self::Nvg => 1.0,
            Self::Thermal => 2.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Nvg => "NVG",
            Self::Thermal => "THERMAL",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::Nvg,
            Self::Nvg => Self::Thermal,
            Self::Thermal => Self::Normal,
        }
    }
}

/// Tactical flashlight cone evaluated directly in the PBR and froxel shaders.
/// It is unshadowed by design (a shadowed spot would need a sixth cascade and a
/// per-cascade re-render), which is fine for its gameplay role: lighting tunnel walls
/// and revealing dust in the beam.
#[derive(Clone, Copy, Debug)]
pub struct SpotLight {
    pub pos: Vec3,
    pub dir: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    pub range: f32,
    /// Cosine of the outer half-angle (0.86 ≈ 31°).
    pub outer_cos: f32,
}

/// Visible or IR laser sight, drawn as an additive billboard beam plus an impact dot.
#[derive(Clone, Copy, Debug)]
pub struct LaserSight {
    pub start: Vec3,
    pub end: Vec3,
    pub intensity: f32,
    /// IR lasers are only rendered while the NVG overlay is active.
    pub ir: bool,
}

/// Per-frame gameplay visual effects handed to the renderer without widening the
/// signature of `render_frame` every time a new toggle appears.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameFx {
    pub spot: Option<SpotLight>,
    pub laser: Option<LaserSight>,
    pub view_mode: ViewMode,
}
