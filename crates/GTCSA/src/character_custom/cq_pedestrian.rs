//! v0.3.1 WS-P3B — ambient Chongqing pedestrian variants.
//!
//! Six distinct silhouettes built as variations of the existing procedural
//! 17-bone character templates: no new textures, no new GLBs — each variant
//! reuses one of the shipped crowd rigs and adds a cheap shared-mesh accessory
//! (umbrella, tote, vendor cart/stool, phone, cane) drawn from the map's box /
//! sphere meshes. Colour, height and width come from the table below.
//!
//! Selection is deterministic from an integer seed and the rain flag, so the
//! same seed always yields the same pedestrian and umbrellas only ever appear
//! while `WeatherMode::Monsoon` (rain) is active.

use engine_render::DrawCmd;
use glam::{Mat4, Vec3};

/// The six ambient CQ pedestrian silhouettes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CqPedestrianKind {
    /// Office commuter in a long coat, walking the Minzu / Minquan sidewalks.
    Commuter,
    /// Shopper carrying a tote bag near the plaza and street frontage.
    Shopper,
    /// Street vendor standing behind a small cart with a folding stool.
    StreetVendor,
    /// Umbrella carrier — only spawned while it is raining.
    UmbrellaCarrier,
    /// Tourist holding a phone up toward a landmark.
    Tourist,
    /// Elderly walker with a cane and a slower, hunched gait.
    ElderlyWalker,
}

impl CqPedestrianKind {
    /// Table order, used for stable per-slot variation.
    pub const ALL: [Self; 6] = [
        Self::Commuter,
        Self::Shopper,
        Self::StreetVendor,
        Self::UmbrellaCarrier,
        Self::Tourist,
        Self::ElderlyWalker,
    ];
}

/// Rigid accessory carried by a variant (drawn with shared meshes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CqAccessory {
    None,
    ToteBag,
    VendorStoolCart,
    Umbrella,
    Phone,
    Cane,
}

/// Cheap posture offset applied to the procedural rig's ambient aim/gaze.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CqPosture {
    Upright,
    /// Slight forward hunch (elderly walker).
    Hunched,
    /// Head tilted down toward a raised phone (tourist).
    PhoneRaised,
    /// Relaxed vendor stance behind the cart.
    VendorStance,
}

/// One row of the ambient pedestrian variant table.
#[derive(Clone, Copy, Debug)]
pub struct CqPedestrianVariant {
    pub kind: CqPedestrianKind,
    pub key: &'static str,
    pub label: &'static str,
    /// Existing rigged character GLB reused as the body (no new asset).
    pub glb: &'static str,
    /// Vertical scale relative to the reference rig height.
    pub height_scale: f32,
    /// Horizontal (shoulder / hip) scale.
    pub width_scale: f32,
    /// Colour multiplier applied to the rig material.
    pub tint: Vec3,
    pub accessory: CqAccessory,
    pub posture: CqPosture,
    /// Multiplier on the neutral patrol walk speed.
    pub walk_speed_scale: f32,
    /// Selection weight while dry (umbrella carrier is always 0 here).
    pub dry_weight: f32,
    /// Selection weight while `WeatherMode::Monsoon` is active.
    pub rain_weight: f32,
    /// True for the umbrella-carrying silhouette.
    pub umbrella: bool,
}

/// Six ambient variants. Every row reuses an existing rigged GLB and one of the
/// map's shared meshes, so the whole table adds zero texture memory.
pub const CQ_PEDESTRIAN_VARIANTS: [CqPedestrianVariant; 6] = [
    CqPedestrianVariant {
        kind: CqPedestrianKind::Commuter,
        key: "commuter",
        label: "Commuter",
        glb: "assets/characters/cyber_runner/cyber_runner.glb",
        height_scale: 1.00,
        width_scale: 1.00,
        tint: Vec3::new(0.84, 0.88, 0.98),
        accessory: CqAccessory::None,
        posture: CqPosture::Upright,
        walk_speed_scale: 1.00,
        dry_weight: 24.0,
        rain_weight: 16.0,
        umbrella: false,
    },
    CqPedestrianVariant {
        kind: CqPedestrianKind::Shopper,
        key: "shopper",
        label: "Shopper",
        glb: "assets/characters/crowd/business_woman.glb",
        height_scale: 0.96,
        width_scale: 0.97,
        tint: Vec3::new(1.00, 0.84, 0.80),
        accessory: CqAccessory::ToteBag,
        posture: CqPosture::Upright,
        walk_speed_scale: 0.86,
        dry_weight: 20.0,
        rain_weight: 12.0,
        umbrella: false,
    },
    CqPedestrianVariant {
        kind: CqPedestrianKind::StreetVendor,
        key: "street_vendor",
        label: "Street Vendor",
        glb: "assets/characters/big_fai/big_fai.glb",
        height_scale: 1.00,
        width_scale: 1.08,
        tint: Vec3::new(0.98, 0.82, 0.60),
        accessory: CqAccessory::VendorStoolCart,
        posture: CqPosture::VendorStance,
        walk_speed_scale: 0.35,
        dry_weight: 12.0,
        rain_weight: 6.0,
        umbrella: false,
    },
    CqPedestrianVariant {
        kind: CqPedestrianKind::UmbrellaCarrier,
        key: "umbrella_carrier",
        label: "Umbrella Carrier",
        glb: "assets/characters/crowd/man_tshirt.glb",
        height_scale: 1.00,
        width_scale: 1.00,
        tint: Vec3::new(0.70, 0.78, 0.86),
        accessory: CqAccessory::Umbrella,
        posture: CqPosture::Upright,
        walk_speed_scale: 0.90,
        dry_weight: 0.0,
        rain_weight: 45.0,
        umbrella: true,
    },
    CqPedestrianVariant {
        kind: CqPedestrianKind::Tourist,
        key: "tourist",
        label: "Tourist",
        glb: "assets/characters/crowd/hiker.glb",
        height_scale: 1.02,
        width_scale: 0.96,
        tint: Vec3::new(0.94, 0.90, 0.76),
        accessory: CqAccessory::Phone,
        posture: CqPosture::PhoneRaised,
        walk_speed_scale: 0.78,
        dry_weight: 16.0,
        rain_weight: 10.0,
        umbrella: false,
    },
    CqPedestrianVariant {
        kind: CqPedestrianKind::ElderlyWalker,
        key: "elderly_walker",
        label: "Elderly Walker",
        glb: "assets/characters/auntie_mei/auntie_mei.glb",
        height_scale: 0.93,
        width_scale: 0.94,
        tint: Vec3::new(0.90, 0.86, 0.84),
        accessory: CqAccessory::Cane,
        posture: CqPosture::Hunched,
        walk_speed_scale: 0.62,
        dry_weight: 14.0,
        rain_weight: 11.0,
        umbrella: false,
    },
];

/// Whole variant table.
pub fn cq_pedestrian_variants() -> &'static [CqPedestrianVariant] {
    &CQ_PEDESTRIAN_VARIANTS
}

/// Table lookup by silhouette kind.
pub fn variant_by_kind(kind: CqPedestrianKind) -> &'static CqPedestrianVariant {
    CQ_PEDESTRIAN_VARIANTS
        .iter()
        .find(|variant| variant.kind == kind)
        .unwrap_or(&CQ_PEDESTRIAN_VARIANTS[0])
}

const fn mix_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

/// Deterministically picks one variant for `seed`.
///
/// In dry weather the umbrella carrier has weight `0` and can never be chosen.
/// In rain it receives the largest single weight (`45/100`), so roughly 45 % of
/// the ambient crowd opens an umbrella under `WeatherMode::Monsoon`.
pub fn variant_for_seed(seed: u32, rain: bool) -> &'static CqPedestrianVariant {
    let weights: [f32; 6] = std::array::from_fn(|i| {
        if rain {
            CQ_PEDESTRIAN_VARIANTS[i].rain_weight
        } else {
            CQ_PEDESTRIAN_VARIANTS[i].dry_weight
        }
    });
    let total: f32 = weights.iter().sum();
    if total <= 0.0 {
        return &CQ_PEDESTRIAN_VARIANTS[0];
    }
    let h = mix_u32(seed.wrapping_mul(0x9E37_79B9) ^ 0x5EED_C0DE);
    let pick = ((h & 0xFFFF) as f32 / 65535.0) * total;
    let mut acc = 0.0;
    for (index, weight) in weights.iter().enumerate() {
        acc += *weight;
        if pick <= acc && *weight > 0.0 {
            return &CQ_PEDESTRIAN_VARIANTS[index];
        }
    }
    // Fall back to the last variant that has a positive weight for this weather.
    CQ_PEDESTRIAN_VARIANTS
        .iter()
        .zip(weights.iter())
        .rev()
        .find(|(_, weight)| **weight > 0.0)
        .map(|(variant, _)| variant)
        .unwrap_or(&CQ_PEDESTRIAN_VARIANTS[0])
}

/// Shared mesh / material ids used to draw the cheap accessories.
#[derive(Clone, Copy, Debug)]
pub struct CqAccessoryMeshes {
    pub box_mesh: usize,
    pub sphere_mesh: usize,
    /// Tintable cloth / canvas / canopy material (existing ceramic material).
    pub mat_cloth: usize,
    pub mat_metal: usize,
    pub mat_wood: usize,
}

fn push_box(
    out: &mut Vec<DrawCmd>,
    mesh: &CqAccessoryMeshes,
    char_world: Mat4,
    local_pos: Vec3,
    local_scale: Vec3,
    local_rot: Mat4,
    material_id: usize,
    tint: Vec3,
    snow_weight: f32,
) {
    out.push(DrawCmd {
        mesh_id: mesh.box_mesh,
        material_id,
        model: char_world
            * Mat4::from_translation(local_pos)
            * local_rot
            * Mat4::from_scale(local_scale),
        tint,
        snow_weight,
        cast_shadow: true,
    });
}

/// Appends the variant's accessory draws in character-local space.
///
/// `char_world` is the body's world matrix (translation * body yaw * scale);
/// local +Z is the character front, +X is the character's left? (mirror-safe:
/// accessories are placed on one side consistently with the rig's hand).
/// Every accessory reuses the map's shared box/sphere meshes, so the whole
/// crowd adds at most 3 draw calls per NPC and zero texture memory.
pub fn append_cq_accessory_draws(
    variant: &CqPedestrianVariant,
    umbrella_open: bool,
    char_world: Mat4,
    mesh: &CqAccessoryMeshes,
    snow_weight: f32,
    out: &mut Vec<DrawCmd>,
) {
    let cloth = variant.tint;
    match variant.accessory {
        CqAccessory::None => {}
        CqAccessory::ToteBag => {
            // Canvas tote hanging at the right hip plus a shoulder strap.
            push_box(
                out,
                mesh,
                char_world,
                Vec3::new(0.29, 0.94, 0.02),
                Vec3::new(0.12, 0.34, 0.30),
                Mat4::IDENTITY,
                mesh.mat_cloth,
                Vec3::new(0.74, 0.58, 0.40) * cloth,
                snow_weight,
            );
            push_box(
                out,
                mesh,
                char_world,
                Vec3::new(0.25, 1.28, 0.02),
                Vec3::new(0.035, 0.34, 0.05),
                Mat4::IDENTITY,
                mesh.mat_cloth,
                Vec3::new(0.46, 0.34, 0.24) * cloth,
                snow_weight,
            );
        }
        CqAccessory::Umbrella => {
            if !umbrella_open {
                return;
            }
            // Shaft from the right hand up to a wide domed canopy.
            push_box(
                out,
                mesh,
                char_world,
                Vec3::new(0.24, 1.44, 0.10),
                Vec3::new(0.026, 0.94, 0.026),
                Mat4::IDENTITY,
                mesh.mat_metal,
                Vec3::new(0.16, 0.17, 0.20),
                snow_weight,
            );
            out.push(DrawCmd {
                mesh_id: mesh.sphere_mesh,
                material_id: mesh.mat_cloth,
                model: char_world
                    * Mat4::from_translation(Vec3::new(0.24, 2.04, 0.10))
                    * Mat4::from_scale(Vec3::new(0.72, 0.16, 0.72)),
                tint: Vec3::new(0.28, 0.36, 0.52) * cloth.max(Vec3::splat(0.55)),
                snow_weight,
                cast_shadow: true,
            });
        }
        CqAccessory::VendorStoolCart => {
            // Small wheeled cart in front of the vendor and a folding stool.
            push_box(
                out,
                mesh,
                char_world,
                Vec3::new(0.56, 0.46, 0.18),
                Vec3::new(0.64, 0.46, 0.96),
                Mat4::IDENTITY,
                mesh.mat_wood,
                Vec3::new(0.72, 0.52, 0.34) * cloth,
                snow_weight,
            );
            push_box(
                out,
                mesh,
                char_world,
                Vec3::new(0.56, 0.74, 0.18),
                Vec3::new(0.72, 0.07, 1.04),
                Mat4::IDENTITY,
                mesh.mat_cloth,
                Vec3::new(0.86, 0.72, 0.48),
                snow_weight,
            );
            push_box(
                out,
                mesh,
                char_world,
                Vec3::new(-0.46, 0.44, -0.10),
                Vec3::new(0.32, 0.06, 0.32),
                Mat4::IDENTITY,
                mesh.mat_metal,
                Vec3::new(0.38, 0.40, 0.42),
                snow_weight,
            );
        }
        CqAccessory::Phone => {
            // Raised right hand holding a small glowing phone.
            push_box(
                out,
                mesh,
                char_world,
                Vec3::new(0.15, 1.38, 0.30),
                Vec3::new(0.075, 0.145, 0.016),
                Mat4::from_rotation_x(-0.35),
                mesh.mat_metal,
                Vec3::new(0.42, 0.70, 1.00),
                snow_weight,
            );
        }
        CqAccessory::Cane => {
            push_box(
                out,
                mesh,
                char_world,
                Vec3::new(0.28, 0.48, 0.18),
                Vec3::new(0.028, 0.94, 0.028),
                Mat4::from_rotation_x(0.12),
                mesh.mat_wood,
                Vec3::new(0.46, 0.33, 0.22) * cloth,
                snow_weight,
            );
        }
    }
}

/// Extra forward pitch (radians) applied to the rig's ambient look for a posture.
pub const fn posture_pitch_offset(posture: CqPosture) -> f32 {
    match posture {
        CqPosture::Upright => 0.0,
        CqPosture::Hunched => -0.12,
        CqPosture::PhoneRaised => -0.20,
        CqPosture::VendorStance => -0.04,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_table_is_distinct_and_uses_existing_rigs() {
        let variants = cq_pedestrian_variants();
        assert_eq!(variants.len(), CqPedestrianKind::ALL.len());
        let mut keys = std::collections::HashSet::new();
        let mut glbs = std::collections::HashSet::new();
        let mut kinds = std::collections::HashSet::new();
        for variant in variants {
            assert!(keys.insert(variant.key), "duplicate key {}", variant.key);
            assert!(glbs.insert(variant.glb), "duplicate glb {}", variant.glb);
            assert!(
                kinds.insert(variant.kind),
                "duplicate kind {:?}",
                variant.kind
            );
            assert!(variant.glb.starts_with("assets/characters/"));
            assert!((0.8..=1.15).contains(&variant.height_scale));
            assert!((0.8..=1.15).contains(&variant.width_scale));
            assert!(variant.walk_speed_scale > 0.0 && variant.walk_speed_scale <= 1.2);
            assert!(variant.tint.min_element() >= 0.0 && variant.tint.max_element() <= 1.2);
        }
        assert_eq!(
            variants.iter().filter(|v| v.umbrella).count(),
            1,
            "exactly one umbrella silhouette"
        );
        assert_eq!(
            variants
                .iter()
                .filter(|v| v.accessory != CqAccessory::None)
                .count(),
            5,
            "every non-commuter silhouette carries a cheap accessory"
        );
    }

    #[test]
    fn variant_selection_is_deterministic_and_umbrella_only_in_rain() {
        for seed in 0..256u32 {
            let dry_a = variant_for_seed(seed, false);
            let dry_b = variant_for_seed(seed, false);
            assert_eq!(dry_a.kind, dry_b.kind);
            assert!(
                !dry_a.umbrella && dry_a.accessory != CqAccessory::Umbrella,
                "seed {seed} produced an umbrella in dry weather"
            );
            let rain_a = variant_for_seed(seed, true);
            let rain_b = variant_for_seed(seed, true);
            assert_eq!(rain_a.kind, rain_b.kind);
            assert!(rain_a.dry_weight >= 0.0 && rain_a.rain_weight > 0.0);
        }
        let rain_umbrellas = (0..1000u32)
            .filter(|seed| variant_for_seed(*seed, true).umbrella)
            .count();
        assert!(
            (380..=520).contains(&rain_umbrellas),
            "rain umbrella probability should be ~45%, got {rain_umbrellas}/1000"
        );
        let dry_umbrellas = (0..1000u32)
            .filter(|seed| variant_for_seed(*seed, false).umbrella)
            .count();
        assert_eq!(dry_umbrellas, 0);
    }

    #[test]
    fn every_silhouette_is_reachable_and_posture_offsets_are_bounded() {
        let mut seen = std::collections::HashSet::new();
        for seed in 0..400u32 {
            seen.insert(variant_for_seed(seed, false).kind);
            seen.insert(variant_for_seed(seed, true).kind);
        }
        assert_eq!(seen.len(), CqPedestrianKind::ALL.len());
        for kind in CqPedestrianKind::ALL {
            let variant = variant_by_kind(kind);
            assert_eq!(variant.kind, kind);
            let pitch = posture_pitch_offset(variant.posture);
            assert!(pitch.abs() <= 0.25);
        }
    }

    #[test]
    fn accessory_draws_are_bounded_and_finite() {
        let mesh = CqAccessoryMeshes {
            box_mesh: 1,
            sphere_mesh: 2,
            mat_cloth: 3,
            mat_metal: 4,
            mat_wood: 5,
        };
        let world = Mat4::from_translation(Vec3::new(10.0, 2.0, -5.0)) * Mat4::from_rotation_y(0.7);
        for variant in cq_pedestrian_variants() {
            let mut out = Vec::new();
            append_cq_accessory_draws(variant, true, world, &mesh, 0.0, &mut out);
            assert!(out.len() <= 3, "{} draws {}", variant.key, out.len());
            if variant.accessory == CqAccessory::None {
                assert!(out.is_empty());
            }
            for cmd in &out {
                assert!(cmd.model.to_cols_array().iter().all(|v| v.is_finite()));
            }
            // Umbrella never draws when closed (dry weather).
            if variant.umbrella {
                let mut closed = Vec::new();
                append_cq_accessory_draws(variant, false, world, &mesh, 0.0, &mut closed);
                assert!(closed.is_empty());
            }
        }
    }
}
