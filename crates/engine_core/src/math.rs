use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialKind {
    Snow,
    Concrete,
    Wood,
    Metal,
    Glass,
    Stone,
    Flesh,
    Sand,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceDamageStyle {
    Crumble,
    Splinter,
    Shatter,
    ChipAndBreach,
    DentAndSpark,
    Organic,
}

#[derive(Clone, Copy, Debug)]
pub struct SurfaceProps {
    pub kind: MaterialKind,
    /// Energy lost per meter of penetration (higher = harder to wallbang).
    pub penetration_cost_per_m: f32,
    /// Minimum grazing dot threshold for ricochet (1.0 - cos).
    pub ricochet_cos: f32,
    pub destructible: bool,
    /// Relative structural toughness multiplier for breach vs surface chip (1.0 = concrete baseline).
    pub strength: f32,
    pub style: SurfaceDamageStyle,
}

impl MaterialKind {
    pub fn props(self) -> SurfaceProps {
        match self {
            Self::Snow => SurfaceProps {
                kind: self,
                penetration_cost_per_m: 0.9,
                ricochet_cos: 0.05,
                destructible: false,
                strength: 0.35,
                style: SurfaceDamageStyle::Crumble,
            },
            Self::Sand => SurfaceProps {
                kind: self,
                penetration_cost_per_m: 1.6,
                ricochet_cos: 0.03,
                destructible: true,
                strength: 0.45,
                style: SurfaceDamageStyle::Crumble,
            },
            Self::Wood => SurfaceProps {
                kind: self,
                penetration_cost_per_m: 1.4,
                ricochet_cos: 0.12,
                destructible: true,
                strength: 0.65,
                style: SurfaceDamageStyle::Splinter,
            },
            Self::Glass => SurfaceProps {
                kind: self,
                penetration_cost_per_m: 0.25,
                ricochet_cos: 0.02,
                destructible: true,
                strength: 0.18,
                style: SurfaceDamageStyle::Shatter,
            },
            Self::Concrete | Self::Stone => SurfaceProps {
                kind: self,
                penetration_cost_per_m: 4.5,
                ricochet_cos: 0.22,
                destructible: true,
                strength: if self == Self::Stone { 1.35 } else { 1.15 },
                style: SurfaceDamageStyle::ChipAndBreach,
            },
            Self::Metal => SurfaceProps {
                kind: self,
                penetration_cost_per_m: 9.0,
                ricochet_cos: 0.34,
                destructible: false,
                strength: 2.8,
                style: SurfaceDamageStyle::DentAndSpark,
            },
            Self::Flesh => SurfaceProps {
                kind: self,
                penetration_cost_per_m: 2.2,
                ricochet_cos: 0.0,
                destructible: false,
                strength: 1.0,
                style: SurfaceDamageStyle::Organic,
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn from_center_half(center: Vec3, half: Vec3) -> Self {
        Self {
            min: center - half,
            max: center + half,
        }
    }

    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn half_extents(self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    pub fn contains_point(self, p: Vec3) -> bool {
        p.x >= self.min.x
            && p.x <= self.max.x
            && p.y >= self.min.y
            && p.y <= self.max.y
            && p.z >= self.min.z
            && p.z <= self.max.z
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_penetration_ordering() {
        let glass = MaterialKind::Glass.props();
        let wood = MaterialKind::Wood.props();
        let metal = MaterialKind::Metal.props();
        assert!(glass.penetration_cost_per_m < wood.penetration_cost_per_m);
        assert!(wood.penetration_cost_per_m < metal.penetration_cost_per_m);
        assert!(wood.destructible && !metal.destructible);
    }
}
