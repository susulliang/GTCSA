//! v0.2.3 Workstream D — runtime character customization.
//!
//! Three layers, all CPU-side except the single texture upload hook:
//!
//! * [`CharacterAppearance`] — the nine player-facing selectors plus the base
//!   rig registry. The 10 byte wire mirror matches
//!   `engine_core::net_protocol::CharacterAppearanceNet` slot for slot.
//! * [`palette_baker`] — paints the 256x256 / 16-tile albedo + ORM palette at
//!   runtime and caches up to 128 variants behind a [`TextureUploader`] seam.
//! * [`attachments`] — rigid headwear / back gear GLBs on the `BONE_HEAD` and
//!   `BONE_CHEST` sockets.
//!
//! Coordinator G wires the call sites (`main.rs`, `hud_view.rs`, `menu.rs`,
//! `remote_players.rs`); nothing in this module touches gameplay state.
#![allow(dead_code)] // consumers land with the Coordinator integration merge

pub mod attachments;
pub mod cq_pedestrian;
pub mod palette_baker;

#[allow(unused_imports)] // public surface consumed by the Coordinator merge
pub use cq_pedestrian::{
    CQ_PEDESTRIAN_VARIANTS, CqAccessory, CqAccessoryMeshes, CqPedestrianKind, CqPedestrianVariant,
    CqPosture, append_cq_accessory_draws, cq_pedestrian_variants, posture_pitch_offset,
    variant_by_kind, variant_for_seed,
};

#[allow(unused_imports)] // public surface consumed by the Coordinator merge
pub use attachments::{
    ATTACHMENT_DIR, AttachmentDraw, AttachmentDraws, AttachmentLibrary, AttachmentSpec, BackGearId,
    HeadwearId, MAX_ATTACHMENT_DRAWS, attachment_root, back_gear_spec, headwear_spec,
    populated_sockets,
};
#[allow(unused_imports)] // public surface consumed by the Coordinator merge
pub use palette_baker::{
    APPEARANCE_ATLAS_SIZE, APPEARANCE_TILE_COUNT, APPEARANCE_TILE_SIZE, AppearanceMaterialCache,
    PALETTE_CACHE_CAP, PaletteBake, PaletteBaker, RendererTextureUploader, TextureUploader,
    bake_appearance,
};

use glam::Vec3;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Wire layout (mirrors engine_core::net_protocol::CharacterAppearanceNet)
// ---------------------------------------------------------------------------

/// Bytes in the fixed appearance mirror.
pub const APPEARANCE_WIRE_LEN: usize = 10;
/// Appearance layout version written into slot 0.
pub const APPEARANCE_SCHEMA_VERSION: u8 = 1;
/// Slot 0: layout version.
pub const APPEARANCE_SLOT_VERSION: usize = 0;
/// Slot 1: base rig id (`0=Sul .. 8=Police`).
pub const APPEARANCE_SLOT_BASE_RIG: usize = 1;
/// Slot 2: skin tone index (`0..=6`).
pub const APPEARANCE_SLOT_SKIN: usize = 2;
/// Slot 3: hair colour index (`0..=8`).
pub const APPEARANCE_SLOT_HAIR: usize = 3;
/// Slot 4: top palette index (`0..=16`).
pub const APPEARANCE_SLOT_TOP: usize = 4;
/// Slot 5: bottom palette index (`0..=12`).
pub const APPEARANCE_SLOT_BOTTOM: usize = 5;
/// Slot 6: accent index (`0..=8`).
pub const APPEARANCE_SLOT_ACCENT: usize = 6;
/// Slot 7: headwear id (`0=None .. 5=Beanie`).
pub const APPEARANCE_SLOT_HEADWEAR: usize = 7;
/// Slot 8: back gear id (`0=None .. 3=ShoulderHolster`).
pub const APPEARANCE_SLOT_BACK_GEAR: usize = 8;
/// Slot 9: build preset (`0=Lean .. 3=Tall`).
pub const APPEARANCE_SLOT_BUILD: usize = 9;

/// Highest accepted value per slot; the SFU mirrors this exact table.
pub const APPEARANCE_SLOT_MAX: [u8; APPEARANCE_WIRE_LEN] = [1, 8, 6, 8, 16, 12, 8, 5, 3, 3];

/// Selectable base rigs (`base_rig_id` selector width).
pub const BASE_RIG_COUNT: u8 = 9;
/// Realistic skin tones.
pub const SKIN_TONE_COUNT: u8 = 7;
/// Hair colourways.
pub const HAIR_COLOR_COUNT: u8 = 9;
/// Jacket / shirt colourways (leather, nylon, cotton, hi-vis).
pub const TOP_PALETTE_COUNT: u8 = 17;
/// Trouser colourways (cargo, denim, slacks, tactical camo).
pub const BOTTOM_PALETTE_COUNT: u8 = 13;
/// Neon trim / badge / tie accents.
pub const ACCENT_COUNT: u8 = 9;

/// Every selector combination the wire can carry.
pub const APPEARANCE_VARIANT_COUNT: u64 = BASE_RIG_COUNT as u64
    * SKIN_TONE_COUNT as u64
    * HAIR_COLOR_COUNT as u64
    * TOP_PALETTE_COUNT as u64
    * BOTTOM_PALETTE_COUNT as u64
    * ACCENT_COUNT as u64
    * attachments::HEADWEAR_COUNT as u64
    * attachments::BACK_GEAR_COUNT as u64
    * BUILD_PRESET_COUNT as u64;

// ---------------------------------------------------------------------------
// Base rig registry
// ---------------------------------------------------------------------------

/// One selectable character rig. Heights are the authored GLB heights and must
/// never be rescaled: gameplay metrics read `height_m`.
#[derive(Clone, Copy, Debug)]
pub struct BaseRig {
    /// Selector value (`base_rig_id`).
    pub id: u8,
    /// Stable lowercase key used by manifests and the appearance hash.
    pub key: &'static str,
    /// HUD label.
    pub label: &'static str,
    /// Repo-relative GLB path loaded through `RiggedCharacter::load`.
    pub glb: &'static str,
    /// Authored height in metres (feet at y = 0).
    pub height_m: f32,
}

/// The nine selectable rigs, in selector order (`0=Sul .. 8=Police`).
pub const BASE_RIGS: [BaseRig; BASE_RIG_COUNT as usize] = [
    BaseRig {
        id: 0,
        key: "sul",
        label: "Sul",
        glb: "assets/characters/sul_rigged.glb",
        height_m: 1.80,
    },
    BaseRig {
        id: 1,
        key: "botty",
        label: "Botty",
        glb: "assets/characters/ai_robot_rigged.glb",
        height_m: 1.80,
    },
    BaseRig {
        id: 2,
        key: "ninja",
        label: "Cyber Ninja",
        glb: "assets/characters/cyber_ninja_rigged.glb",
        height_m: 1.80,
    },
    BaseRig {
        id: 3,
        key: "punk",
        label: "Punk",
        glb: "assets/characters/punk_rigged.glb",
        height_m: 1.80,
    },
    BaseRig {
        id: 4,
        key: "swat",
        label: "SWAT",
        glb: "assets/characters/swat_rigged.glb",
        height_m: 1.80,
    },
    BaseRig {
        id: 5,
        key: "scifi",
        label: "Sci-Fi",
        glb: "assets/characters/scifi_rigged.glb",
        height_m: 1.80,
    },
    BaseRig {
        id: 6,
        key: "runner",
        label: "Cyber Runner",
        glb: "assets/characters/cyber_runner/cyber_runner.glb",
        height_m: 1.80,
    },
    BaseRig {
        id: 7,
        key: "triad_guard",
        label: "Triads Guard",
        glb: "assets/characters/triad_guard/triad_guard.glb",
        height_m: 2.00,
    },
    BaseRig {
        id: 8,
        key: "police",
        label: "Police Patrol",
        glb: "assets/characters/police/police.glb",
        height_m: 1.80,
    },
];

/// Registry lookup by selector value; out-of-range ids fall back to rig 0.
pub fn base_rig(id: u8) -> &'static BaseRig {
    BASE_RIGS
        .get(id as usize)
        .unwrap_or(&BASE_RIGS[APPEARANCE_SLOT_VERSION])
}

/// Reference height the attachment sockets are authored against.
pub const REFERENCE_RIG_HEIGHT_M: f32 = 1.80;

// ---------------------------------------------------------------------------
// Build presets
// ---------------------------------------------------------------------------

/// Body-shape presets. `width` scales X/Y, `height` scales the whole character.
#[derive(Clone, Copy, Debug)]
pub struct BuildPreset {
    /// Selector value.
    pub id: u8,
    /// Stable key.
    pub key: &'static str,
    /// HUD label.
    pub label: &'static str,
    /// Uniform XY (shoulder / chest) multiplier.
    pub width_scale: f32,
    /// Uniform XYZ (overall height) multiplier.
    pub height_scale: f32,
}

/// Number of build presets (`build_preset` selector width).
pub const BUILD_PRESET_COUNT: u8 = 4;

/// Lean / Standard / Stocky / Tall, in selector order.
pub const BUILD_PRESETS: [BuildPreset; BUILD_PRESET_COUNT as usize] = [
    BuildPreset {
        id: 0,
        key: "lean",
        label: "Lean",
        width_scale: 0.95,
        height_scale: 1.00,
    },
    BuildPreset {
        id: 1,
        key: "standard",
        label: "Standard",
        width_scale: 1.00,
        height_scale: 1.00,
    },
    BuildPreset {
        id: 2,
        key: "stocky",
        label: "Stocky",
        width_scale: 1.08,
        height_scale: 1.00,
    },
    BuildPreset {
        id: 3,
        key: "tall",
        label: "Tall",
        width_scale: 1.00,
        height_scale: 1.05,
    },
];

/// Build preset lookup by selector value; out-of-range ids fall back to Standard.
pub fn build_preset(id: u8) -> &'static BuildPreset {
    BUILD_PRESETS.get(id as usize).unwrap_or(&BUILD_PRESETS[1])
}

// ---------------------------------------------------------------------------
// CharacterAppearance
// ---------------------------------------------------------------------------

/// The nine player-facing selectors plus their serde mirror.
///
/// Field order is the wire order; `to_net` / `from_net` are the only places
/// that know about byte slots, so the layout stays in one spot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CharacterAppearance {
    /// `0=Sul, 1=Botty, 2=Ninja, 3=Punk, 4=Swat, 5=Scifi, 6=Runner, 7=TriadGuard, 8=Police`.
    pub base_rig_id: u8,
    /// `0..=6` realistic skin tones.
    pub skin_tone_idx: u8,
    /// `0..=8` hair colourways.
    pub hair_color_idx: u8,
    /// `0..=16` jacket / shirt colourway and material family.
    pub top_palette_idx: u8,
    /// `0..=12` trousers.
    pub bottom_palette_idx: u8,
    /// `0..=8` neon trim / badge / tie.
    pub accent_idx: u8,
    /// `0=None, 1=BaseballCap, 2=MotorcycleHelmet, 3=RiotHelmet, 4=CyberVisor, 5=Beanie`.
    pub headwear_id: u8,
    /// `0=None, 1=CourierBackpack, 2=TacticalSling, 3=ShoulderHolster`.
    pub back_gear_id: u8,
    /// `0=Lean, 1=Standard, 2=Stocky, 3=Tall`.
    pub build_preset: u8,
}

impl CharacterAppearance {
    /// The default Sul look, identical to the all-zero legacy wire array.
    pub const DEFAULT: Self = Self {
        base_rig_id: 0,
        skin_tone_idx: 0,
        hair_color_idx: 0,
        top_palette_idx: 0,
        bottom_palette_idx: 0,
        accent_idx: 0,
        headwear_id: 0,
        back_gear_id: 0,
        build_preset: 0,
    };

    /// The look the local player boots with (and the fallback when the profile
    /// has never stored an appearance).
    ///
    /// v0.2.13 item 2: the boot look is bare — no cap, no backpack. Wearables are
    /// opt-in through the inventory panel, so nothing is assumed equipped and
    /// `headwear_id`/`back_gear_id` stay `0` (= `None`) until the player equips
    /// something.
    pub fn player_default() -> Self {
        Self::DEFAULT
    }

    /// Explicit equipped state of both wearable sockets.
    ///
    /// `None` means the socket is empty; the inventory panel owns the choice and
    /// writes it back through [`Self::with_equipment`].
    pub fn equipment(&self) -> (HeadwearId, BackGearId) {
        (self.headwear(), self.back_gear())
    }

    /// Applies an equipped-state pair (see [`Self::equipment`]).
    pub fn with_equipment(mut self, head: HeadwearId, back: BackGearId) -> Self {
        self.headwear_id = head.id();
        self.back_gear_id = back.id();
        self.sanitized()
    }

    /// Base rig registry entry for this appearance.
    pub fn base_rig(&self) -> &'static BaseRig {
        base_rig(self.base_rig_id)
    }

    /// Build preset entry for this appearance.
    pub fn build(&self) -> &'static BuildPreset {
        build_preset(self.build_preset)
    }

    /// Headwear enum for this appearance.
    pub fn headwear(&self) -> HeadwearId {
        HeadwearId::from_id(self.headwear_id)
    }

    /// Back gear enum for this appearance.
    pub fn back_gear(&self) -> BackGearId {
        BackGearId::from_id(self.back_gear_id)
    }

    /// Clamps every selector into its documented range.
    pub fn sanitized(self) -> Self {
        Self {
            base_rig_id: self
                .base_rig_id
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_BASE_RIG]),
            skin_tone_idx: self
                .skin_tone_idx
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_SKIN]),
            hair_color_idx: self
                .hair_color_idx
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_HAIR]),
            top_palette_idx: self
                .top_palette_idx
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_TOP]),
            bottom_palette_idx: self
                .bottom_palette_idx
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_BOTTOM]),
            accent_idx: self
                .accent_idx
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_ACCENT]),
            headwear_id: self
                .headwear_id
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_HEADWEAR]),
            back_gear_id: self
                .back_gear_id
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_BACK_GEAR]),
            build_preset: self
                .build_preset
                .min(APPEARANCE_SLOT_MAX[APPEARANCE_SLOT_BUILD]),
        }
    }

    /// True when every selector is inside its documented range.
    pub fn is_valid(&self) -> bool {
        *self == self.sanitized()
    }

    /// Fixed 10 byte mirror: `[version, base_rig, skin, hair, top, bottom,
    /// accent, headwear, back_gear, build]`.
    ///
    /// Coordinator G hands this to
    /// `engine_core::net_protocol::CharacterAppearanceNet::from_bytes`, and
    /// `from_net` consumes `CharacterAppearanceNet::to_bytes()`.
    pub fn to_net(&self) -> [u8; APPEARANCE_WIRE_LEN] {
        let app = self.sanitized();
        [
            APPEARANCE_SCHEMA_VERSION,
            app.base_rig_id,
            app.skin_tone_idx,
            app.hair_color_idx,
            app.top_palette_idx,
            app.bottom_palette_idx,
            app.accent_idx,
            app.headwear_id,
            app.back_gear_id,
            app.build_preset,
        ]
    }

    /// Rebuilds an appearance from the 10 byte mirror. Slot 0 (the layout
    /// version) is accepted for any value `0..=APPEARANCE_SCHEMA_VERSION` and
    /// out-of-range selectors are clamped, so a hostile peer cannot panic a
    /// renderer.
    pub fn from_net(bytes: [u8; APPEARANCE_WIRE_LEN]) -> Self {
        Self {
            base_rig_id: bytes[APPEARANCE_SLOT_BASE_RIG],
            skin_tone_idx: bytes[APPEARANCE_SLOT_SKIN],
            hair_color_idx: bytes[APPEARANCE_SLOT_HAIR],
            top_palette_idx: bytes[APPEARANCE_SLOT_TOP],
            bottom_palette_idx: bytes[APPEARANCE_SLOT_BOTTOM],
            accent_idx: bytes[APPEARANCE_SLOT_ACCENT],
            headwear_id: bytes[APPEARANCE_SLOT_HEADWEAR],
            back_gear_id: bytes[APPEARANCE_SLOT_BACK_GEAR],
            build_preset: bytes[APPEARANCE_SLOT_BUILD],
        }
        .sanitized()
    }

    /// Authored rig height multiplied by the build preset height multiplier.
    pub fn height_m(&self) -> f32 {
        self.base_rig().height_m * self.build().height_scale
    }

    /// Socket scale for attachments: authored height / 1.80 m reference, so a
    /// 2.00 m Triads Guard gets a proportionally larger helmet.
    pub fn socket_scale(&self) -> f32 {
        (self.base_rig().height_m / REFERENCE_RIG_HEIGHT_M).clamp(0.8, 1.4)
    }

    /// Non-uniform body scale applied to the skinned mesh (`x`/`y` = shoulders,
    /// `z` = depth, kept at 1.0 so the back gear still sits on the spine).
    pub fn body_scale(&self) -> Vec3 {
        let build = self.build();
        Vec3::new(
            build.width_scale,
            build.height_scale,
            build.width_scale * 0.5 + 0.5,
        )
    }

    /// Deterministic seed so two nearby civilians never share the same cloth
    /// grain (and the same appearance always bakes byte-identical tiles).
    pub fn palette_seed(&self) -> u32 {
        let app = self.sanitized();
        let mut h = 0x811C_9DC5u32;
        for byte in [
            app.base_rig_id,
            app.skin_tone_idx,
            app.hair_color_idx,
            app.top_palette_idx,
            app.bottom_palette_idx,
            app.accent_idx,
        ] {
            h ^= byte as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
        h
    }

    /// Per-group noise seeds, so changing one selector only repaints its own
    /// tiles (skin never re-grains the jacket, headwear never repaints at all).
    pub fn tile_seeds(&self) -> [u32; 16] {
        let app = self.sanitized();
        let mix = |salt: u32, selector: u8| -> u32 {
            let mut h = 0x811C_9DC5u32 ^ (app.base_rig_id as u32).wrapping_mul(0x9E37_79B9);
            h ^= salt;
            h = h.wrapping_mul(0x0100_0193);
            h ^= selector as u32;
            h = h.wrapping_mul(0x0100_0193);
            h ^ (h >> 15)
        };
        let skin = mix(0x51E1, app.skin_tone_idx);
        let hair = mix(0x4A17, app.hair_color_idx);
        let garment = mix(0x6017, app.top_palette_idx);
        let bottom = mix(0xB077, app.bottom_palette_idx);
        let accent = mix(0xACC3, app.accent_idx);

        let mut seeds = [garment; 16];
        seeds[palette_baker::tile::SKIN] = skin;
        seeds[palette_baker::tile::STUBBLE] = skin;
        seeds[palette_baker::tile::EYE] = skin;
        seeds[palette_baker::tile::HAIR] = hair;
        seeds[palette_baker::tile::LEATHER] = garment;
        seeds[palette_baker::tile::CANVAS_FABRIC] = garment;
        seeds[palette_baker::tile::TROUSER_DENIM] = bottom;
        seeds[palette_baker::tile::GARMENT_ACCENT] = accent;
        seeds[palette_baker::tile::DETAIL_TRIM] = accent;
        seeds[palette_baker::tile::NEON_CYAN] = accent;
        seeds[palette_baker::tile::NEON_MAGENTA] = accent;
        seeds[palette_baker::tile::RUBBER] = bottom;
        seeds
    }
}

// ---------------------------------------------------------------------------
// Manifest (single source of truth for everything under assets/characters/)
// ---------------------------------------------------------------------------

/// Repo-relative path of the merged character manifest.
pub const CHARACTERS_MANIFEST_PATH: &str = "assets/characters/characters_manifest.json";
/// Legacy pre-v0.2.3 manifest that was folded into [`CHARACTERS_MANIFEST_PATH`].
pub const LEGACY_CHARACTER_MANIFEST_PATH: &str = "assets/characters/character_manifest.json";

/// One `items[]` entry of the merged manifest.
#[derive(Clone, Debug, Deserialize)]
pub struct ManifestItem {
    /// Asset id (`auntie_mei`, `police`, ...).
    pub id: String,
    /// Repo-relative GLB path.
    pub glb: String,
    /// Authored height in metres.
    #[serde(default)]
    pub height: f32,
    /// Triangle count, cross-checked by the tests and `tools/validate_glb.py`.
    #[serde(default)]
    pub triangles: u32,
    /// Draw call count (1 mesh / 1 primitive).
    #[serde(default)]
    pub draw_calls: u32,
}

/// One `base_rigs[]` entry of the merged manifest (owned strings for serde).
#[derive(Clone, Debug, Deserialize)]
pub struct BaseRigEntry {
    /// Selector value.
    pub id: u8,
    /// Stable key.
    pub key: String,
    /// HUD label.
    pub label: String,
    /// Repo-relative GLB path.
    pub glb: String,
    /// Authored height in metres.
    pub height_m: f32,
}

/// The subset of `characters_manifest.json` the runtime needs.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CharacterManifest {
    /// Manifest version string.
    #[serde(default)]
    pub version: String,
    /// Rig contract section.
    #[serde(default)]
    pub rig: ManifestRig,
    /// Base rig registry mirror.
    #[serde(default)]
    pub base_rigs: Vec<BaseRigEntry>,
    /// Character asset items (fixers, named NPCs, police).
    #[serde(default)]
    pub items: Vec<ManifestItem>,
}

/// The `rig` block of the manifest.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ManifestRig {
    /// Canonical joint order (must stay 17 entries).
    #[serde(default)]
    pub bones: Vec<String>,
    /// `BONE_COUNT`.
    #[serde(default)]
    pub bone_count: u32,
    /// Reference height in metres.
    #[serde(default)]
    pub height_m: f32,
}

impl CharacterManifest {
    /// Parses the merged manifest from disk.
    pub fn load(path: &std::path::Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Looks up an item by id.
    pub fn item(&self, id: &str) -> Option<&ManifestItem> {
        self.items.iter().find(|item| item.id == id)
    }
}

/// Loads `assets/characters/characters_manifest.json` from the resolved bundle.
pub fn load_characters_manifest() -> Option<CharacterManifest> {
    CharacterManifest::load(&crate::runtime_paths::asset_path(CHARACTERS_MANIFEST_PATH))
}

// ---------------------------------------------------------------------------
// Startup asset preflight (v0.2.4 Workstream A2)
// ---------------------------------------------------------------------------

/// The four v0.2.2 Fixer rigs, in [`crate::modes::FixerId::ALL`] order. Their
/// GLB lives at `assets/characters/<key>/<key>.glb`.
pub const FIXER_RIG_KEYS: [&str; 4] = ["auntie_mei", "big_fai", "kieran_vance", "zero_nine"];
/// The eight headwear / back-gear attachment GLBs.
pub const ATTACHMENT_GLBS: [&str; 8] = [
    "baseball_cap.glb",
    "motorcycle_helmet.glb",
    "riot_helmet.glb",
    "cyber_visor.glb",
    "beanie.glb",
    "courier_backpack.glb",
    "tactical_sling.glb",
    "shoulder_holster.glb",
];
/// Selectable character rigs that are not appearance-palette base rigs.
pub const ADDITIONAL_SELECTABLE_RIGS: [&str; 1] = ["assets/characters/ronan_rigged.glb"];
/// Files the startup preflight proves: 9 base rigs + 4 fixers + 8 attachments + Ronan.
pub const PREFLIGHT_ASSET_COUNT: usize = BASE_RIG_COUNT as usize
    + FIXER_RIG_KEYS.len()
    + ATTACHMENT_GLBS.len()
    + ADDITIONAL_SELECTABLE_RIGS.len();

/// Result of the startup character/attachment preflight.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssetPreflight {
    /// Files that passed the contract check.
    pub ok: usize,
    /// Files inspected (`PREFLIGHT_ASSET_COUNT`).
    pub total: usize,
    /// One actionable line per failed file, in inspection order.
    pub failures: Vec<String>,
    /// The primary player rig (`sul_rigged.glb`) resolved and validated.
    pub player_rig_ok: bool,
    /// The fallback mannequin resolved and validated.
    pub fallback_rig_ok: bool,
}

impl AssetPreflight {
    pub fn all_ok(&self) -> bool {
        self.failures.is_empty() && self.ok == self.total
    }

    /// Logs one `[assets] characters ok=22/22 root=...` line, or that line plus
    /// one line per failure.
    pub fn log(&self, root: &std::path::Path) {
        println!(
            "[assets] characters ok={}/{} root={}",
            self.ok,
            self.total,
            root.display()
        );
        for failure in &self.failures {
            eprintln!("[assets] {failure}");
        }
        if !self.fallback_rig_ok {
            eprintln!(
                "[assets] WARN fallback rig missing ({}) - a missing player rig would be invisible",
                crate::character_rig::FALLBACK_RIG_PATH
            );
        }
    }
}

/// Proves every shipped character/attachment GLB against the 17-bone /
/// one-primitive contract through the resolved bundle root.
///
/// This runs before any GPU work: `inspect_rig` reads the glTF JSON chunk only.
pub fn preflight_character_assets(paths: &crate::runtime_paths::RuntimePaths) -> AssetPreflight {
    let mut report = AssetPreflight {
        total: PREFLIGHT_ASSET_COUNT,
        ..AssetPreflight::default()
    };
    let mut rig_paths: Vec<String> = BASE_RIGS.iter().map(|rig| rig.glb.to_string()).collect();
    for key in FIXER_RIG_KEYS {
        rig_paths.push(format!("assets/characters/{key}/{key}.glb"));
    }
    rig_paths.extend(
        ADDITIONAL_SELECTABLE_RIGS
            .iter()
            .map(|path| path.to_string()),
    );
    for relative in &rig_paths {
        match inspect_resolved(paths, relative) {
            Ok(_) => report.ok += 1,
            Err(err) => report.failures.push(format!("{relative}: {err}")),
        }
    }
    for glb in ATTACHMENT_GLBS {
        let relative = format!("{}/{}", attachments::ATTACHMENT_DIR, glb);
        match paths.resolve(&relative) {
            None => report.failures.push(format!(
                "MISSING {relative} (root {})",
                paths.root().display()
            )),
            Some(path) => match inspect_attachment(&path) {
                Ok(()) => report.ok += 1,
                Err(err) => report.failures.push(format!("INVALID {relative}: {err}")),
            },
        }
    }
    report.player_rig_ok = inspect_resolved(paths, BASE_RIGS[0].glb).is_ok();
    report.fallback_rig_ok =
        inspect_resolved(paths, crate::character_rig::FALLBACK_RIG_PATH).is_ok();
    report
}

fn inspect_resolved(
    paths: &crate::runtime_paths::RuntimePaths,
    relative: &str,
) -> Result<crate::character_rig::RigContract, String> {
    let path = paths
        .resolve(relative)
        .ok_or_else(|| String::from("missing under the resolved root"))?;
    crate::character_rig::inspect_rig(&path)
}

/// One attachment GLB must parse and hold exactly one mesh / one primitive.
fn inspect_attachment(path: &std::path::Path) -> Result<(), String> {
    let gltf = gltf::Gltf::open(path).map_err(|err| format!("{err}"))?;
    let doc = gltf.document;
    let mut meshes = doc.meshes();
    let mesh = meshes.next().ok_or_else(|| String::from("no mesh"))?;
    if meshes.next().is_some() {
        return Err(String::from("more than one mesh"));
    }
    let primitives = mesh.primitives().count();
    if primitives != 1 {
        return Err(format!("{primitives} primitives, expected 1"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> std::path::PathBuf {
        crate::runtime_paths::RuntimePaths::global()
            .root()
            .to_path_buf()
    }

    #[test]
    fn wire_layout_is_ten_bytes_with_version_first() {
        let app = CharacterAppearance {
            base_rig_id: 7,
            skin_tone_idx: 4,
            hair_color_idx: 8,
            top_palette_idx: 16,
            bottom_palette_idx: 12,
            accent_idx: 8,
            headwear_id: 5,
            back_gear_id: 3,
            build_preset: 3,
        };
        let wire = app.to_net();
        assert_eq!(wire.len(), APPEARANCE_WIRE_LEN);
        assert_eq!(wire[APPEARANCE_SLOT_VERSION], APPEARANCE_SCHEMA_VERSION);
        assert_eq!(wire[APPEARANCE_SLOT_BASE_RIG], 7);
        assert_eq!(wire[APPEARANCE_SLOT_SKIN], 4);
        assert_eq!(wire[APPEARANCE_SLOT_HAIR], 8);
        assert_eq!(wire[APPEARANCE_SLOT_TOP], 16);
        assert_eq!(wire[APPEARANCE_SLOT_BOTTOM], 12);
        assert_eq!(wire[APPEARANCE_SLOT_ACCENT], 8);
        assert_eq!(wire[APPEARANCE_SLOT_HEADWEAR], 5);
        assert_eq!(wire[APPEARANCE_SLOT_BACK_GEAR], 3);
        assert_eq!(wire[APPEARANCE_SLOT_BUILD], 3);
        assert_eq!(CharacterAppearance::from_net(wire), app);
    }

    #[test]
    fn wire_mirror_clamps_hostile_and_legacy_payloads() {
        // A v0.2.2 peer sends an all-zero array: version 0, every selector 0.
        assert_eq!(
            CharacterAppearance::from_net([0; APPEARANCE_WIRE_LEN]),
            CharacterAppearance::DEFAULT
        );
        // Out-of-range selectors are clamped instead of panicking.
        let hostile = [
            APPEARANCE_SCHEMA_VERSION,
            99,
            99,
            99,
            99,
            99,
            99,
            99,
            99,
            99,
        ];
        let app = CharacterAppearance::from_net(hostile);
        assert!(app.is_valid());
        for (slot, max) in APPEARANCE_SLOT_MAX.iter().enumerate().skip(1) {
            assert_eq!(app.to_net()[slot], *max);
        }
    }

    #[test]
    fn slot_max_matches_the_documented_selector_widths() {
        assert_eq!(
            APPEARANCE_SLOT_MAX,
            [
                1,
                BASE_RIG_COUNT - 1,
                SKIN_TONE_COUNT - 1,
                HAIR_COLOR_COUNT - 1,
                TOP_PALETTE_COUNT - 1,
                BOTTOM_PALETTE_COUNT - 1,
                ACCENT_COUNT - 1,
                attachments::HEADWEAR_COUNT - 1,
                attachments::BACK_GEAR_COUNT - 1,
                BUILD_PRESET_COUNT - 1,
            ]
        );
        assert_eq!(APPEARANCE_VARIANT_COUNT, 108_265_248);
    }

    #[test]
    fn base_rig_registry_keeps_authored_heights_and_paths() {
        assert_eq!(BASE_RIGS.len(), BASE_RIG_COUNT as usize);
        for (index, rig) in BASE_RIGS.iter().enumerate() {
            assert_eq!(rig.id as usize, index, "registry order is selector order");
            assert!(rig.height_m >= 1.7 && rig.height_m <= 2.01);
            assert!(
                repo_root().join(rig.glb).is_file(),
                "{} GLB is missing",
                rig.glb
            );
        }
        // The three hand-authored v0.2.2 characters keep their authored heights.
        assert_eq!(base_rig(6).key, "runner");
        assert_eq!(base_rig(6).height_m, 1.80);
        assert_eq!(base_rig(7).key, "triad_guard");
        assert_eq!(base_rig(7).height_m, 2.00);
        assert_eq!(base_rig(8).height_m, 1.80);
        // Out-of-range ids fall back to Sul rather than panicking.
        assert_eq!(base_rig(200).id, 0);
    }

    #[test]
    fn authored_glb_heights_and_17_bone_contract_are_unchanged() {
        let cases = [
            ("assets/characters/silver_fox/silver_fox.glb", 1.80),
            ("assets/characters/triad_guard/triad_guard.glb", 2.00),
            ("assets/characters/cyber_runner/cyber_runner.glb", 1.80),
        ];
        for (relative, expected_height) in cases {
            let path = repo_root().join(relative);
            let (doc, buffers, _images) =
                gltf::import(&path).unwrap_or_else(|e| panic!("load {relative}: {e}"));
            let skin = doc.skins().next().expect("one skin");
            assert_eq!(skin.joints().count(), 17, "{relative}: 17 bones");
            let prim = doc.meshes().next().unwrap().primitives().next().unwrap();
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let mut max_y = f32::MIN;
            for p in reader.read_positions().unwrap() {
                max_y = max_y.max(p[1]);
            }
            assert!(
                (max_y - expected_height).abs() < 0.02,
                "{relative}: authored height {expected_height} m, got {max_y}"
            );
        }
    }

    #[test]
    fn build_presets_keep_standard_identity_and_scale_the_socket() {
        assert_eq!(BUILD_PRESETS.len(), BUILD_PRESET_COUNT as usize);
        assert_eq!(build_preset(1).height_scale, 1.0);
        assert_eq!(
            CharacterAppearance {
                build_preset: 1,
                ..CharacterAppearance::DEFAULT
            }
            .body_scale(),
            Vec3::ONE
        );
        assert_eq!(build_preset(200).id, 1);

        let triad = CharacterAppearance {
            base_rig_id: 7,
            build_preset: 1,
            ..CharacterAppearance::DEFAULT
        };
        assert!((triad.height_m() - 2.00).abs() < 1e-6);
        assert!((triad.socket_scale() - 2.0 / 1.8).abs() < 1e-6);

        let tall = CharacterAppearance {
            build_preset: 3,
            ..CharacterAppearance::DEFAULT
        };
        assert!((tall.height_m() - 1.89).abs() < 1e-6);
        let stocky = CharacterAppearance {
            build_preset: 2,
            ..CharacterAppearance::DEFAULT
        };
        assert!((stocky.body_scale().x - 1.08).abs() < 1e-6);
        assert!((stocky.body_scale().y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn palette_seed_separates_neighbouring_civilians() {
        let a = CharacterAppearance::DEFAULT;
        let b = CharacterAppearance {
            hair_color_idx: 1,
            ..CharacterAppearance::DEFAULT
        };
        assert_eq!(a.palette_seed(), a.palette_seed());
        assert_ne!(a.palette_seed(), b.palette_seed());
        // Attachment-only changes must not repaint the atlas.
        let c = CharacterAppearance {
            headwear_id: 3,
            ..CharacterAppearance::DEFAULT
        };
        assert_eq!(a.palette_seed(), c.palette_seed());
    }

    #[test]
    fn merged_manifest_is_the_single_source_of_truth() {
        let root = repo_root();
        assert!(
            !root.join(LEGACY_CHARACTER_MANIFEST_PATH).exists(),
            "character_manifest.json must stay merged into characters_manifest.json"
        );
        let manifest = load_characters_manifest().expect("merged manifest parses");
        assert_eq!(manifest.rig.bone_count, 17);
        assert_eq!(manifest.rig.bones.len(), 17);
        assert_eq!(manifest.rig.height_m, 1.8);
        assert_eq!(manifest.version, "v0.2.11");

        for id in [
            "police",
            "police_tactical",
            "silver_fox",
            "triad_guard",
            "ronan",
        ] {
            let item = manifest
                .item(id)
                .unwrap_or_else(|| panic!("{id} survived the manifest merge"));
            assert!(root.join(&item.glb).is_file(), "{} GLB missing", item.glb);
            assert!(item.triangles > 0, "{id}: triangles recorded");
            assert_eq!(item.draw_calls, 1, "{id}: one draw call");
        }

        // Every base rig is registered in the merged manifest too.
        assert_eq!(manifest.base_rigs.len(), BASE_RIG_COUNT as usize);
        for (index, rig) in manifest.base_rigs.iter().enumerate() {
            assert_eq!(rig.id as usize, index);
            assert_eq!(rig.glb, BASE_RIGS[index].glb);
            assert_eq!(rig.key, BASE_RIGS[index].key);
            assert!((rig.height_m - BASE_RIGS[index].height_m).abs() < 1e-6);
        }
    }

    #[test]
    fn appearance_serde_round_trips_for_the_lobby_payload() {
        let app = CharacterAppearance {
            base_rig_id: 4,
            skin_tone_idx: 2,
            hair_color_idx: 4,
            top_palette_idx: 9,
            bottom_palette_idx: 6,
            accent_idx: 1,
            headwear_id: 3,
            back_gear_id: 2,
            build_preset: 2,
        };
        let json = serde_json::to_string(&app).unwrap();
        let back: CharacterAppearance = serde_json::from_str(&json).unwrap();
        assert_eq!(back, app);
        assert!(back.is_valid());
    }

    // -----------------------------------------------------------------------
    // v0.2.4 Workstream A: startup preflight, packaged layout, never `None`
    // -----------------------------------------------------------------------

    /// Copies the shipped `assets/characters` tree into a throwaway
    /// `dist/{GTCSA,assets}` layout, like the release packaging does.
    struct PackagedLayout {
        root: std::path::PathBuf,
    }

    impl PackagedLayout {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "gtcsa_a_{}_{}_{}",
                tag,
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            let source = repo_root().join("assets/characters");
            let target = root.join("assets/characters");
            copy_tree(&source, &target);
            std::fs::write(root.join("GTCSA"), b"placeholder").expect("exe placeholder");
            Self { root }
        }
    }

    impl Drop for PackagedLayout {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).expect("create dist dir");
        for entry in std::fs::read_dir(from).expect("read source dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            let target = to.join(entry.file_name());
            if path.is_dir() {
                copy_tree(&path, &target);
            } else {
                std::fs::copy(&path, &target).expect("copy asset");
            }
        }
    }

    #[test]
    fn preflight_reports_every_shipped_character_asset() {
        let report = preflight_character_assets(crate::runtime_paths::RuntimePaths::global());
        assert!(report.all_ok(), "preflight failures: {:?}", report.failures);
        assert_eq!(
            report.total, 22,
            "9 base rigs + 4 fixers + 8 attachments + Ronan"
        );
        assert_eq!(report.ok, 22);
        assert!(report.player_rig_ok, "the Sul rig must validate");
        assert!(
            report.fallback_rig_ok,
            "the fallback mannequin must validate"
        );
    }

    #[test]
    fn character_load_resolves_from_packaged_layout() {
        let dist = PackagedLayout::new("packaged");
        let paths = crate::runtime_paths::RuntimePaths::discover(Some(dist.root.clone()), None);
        assert_eq!(paths.source(), crate::runtime_paths::RootSource::Flag);
        let dist_root = std::fs::canonicalize(&dist.root).expect("canonical dist");
        assert_eq!(paths.root(), dist_root);
        // The packaged layout passes the same preflight the checkout does.
        let report = preflight_character_assets(&paths);
        assert!(
            report.all_ok(),
            "packaged layout failures: {:?}",
            report.failures
        );
        assert_eq!(report.ok, 22);
        // Every load input resolves inside `dist/`, never the dev tree.
        let dev = std::fs::canonicalize(repo_root()).expect("canonical dev root");
        for relative in [BASE_RIGS[0].glb, crate::character_rig::FALLBACK_RIG_PATH] {
            let resolved = paths.resolve(relative).expect("resolved in dist");
            assert!(
                resolved.starts_with(&dist_root),
                "{} escaped the packaged root",
                resolved.display()
            );
            assert!(
                !resolved.starts_with(&dev),
                "dev tree must not be consulted"
            );
            let contract =
                crate::character_rig::inspect_rig(&resolved).expect("rig contract in dist");
            assert_eq!(contract.joints, 17);
            assert_eq!(contract.primitives, 1);
            assert!(contract.skinned);
        }
    }

    #[test]
    fn preflight_lists_per_file_failures_when_the_bundle_is_incomplete() {
        let dist = PackagedLayout::new("partial");
        // Remove every character GLB: the preflight must name each failure and
        // still prove the fallback body is loadable.
        let characters = dist.root.join("assets/characters");
        for entry in std::fs::read_dir(&characters).expect("characters dir") {
            let entry = entry.expect("entry");
            if entry.file_name() != "fallback" {
                let path = entry.path();
                if path.is_dir() {
                    std::fs::remove_dir_all(&path).expect("remove rig dir");
                } else {
                    std::fs::remove_file(&path).expect("remove rig glb");
                }
            }
        }
        let paths = crate::runtime_paths::RuntimePaths::discover(Some(dist.root.clone()), None);
        let report = preflight_character_assets(&paths);
        assert!(!report.all_ok());
        assert_eq!(report.ok, 0, "nothing should validate after removal");
        assert_eq!(report.failures.len(), 22, "one line per failed file");
        assert!(
            report.failures.iter().all(|line| line.contains("sul")
                || line.contains("assets/characters/")
                || line.contains("attachments")),
            "actionable failure lines: {:?}",
            report.failures
        );
        assert!(!report.player_rig_ok);
        assert!(
            report.fallback_rig_ok,
            "fallback survives a broken checkout"
        );
    }

    #[test]
    fn every_base_rig_loads_with_the_17_bone_contract() {
        let paths = crate::runtime_paths::RuntimePaths::global();
        for rig in &BASE_RIGS {
            let path = paths
                .resolve(rig.glb)
                .unwrap_or_else(|| panic!("{} missing under {}", rig.glb, paths.root().display()));
            let contract = crate::character_rig::inspect_rig(&path)
                .unwrap_or_else(|err| panic!("{}: {err}", rig.glb));
            assert_eq!(contract.joints, 17, "{}: 17 bones", rig.key);
            assert_eq!(contract.primitives, 1, "{}: one primitive", rig.key);
            assert!(contract.skinned, "{}: skinned", rig.key);
        }
    }

    #[test]
    fn player_rig_is_never_none_with_shipped_assets() {
        let paths = crate::runtime_paths::RuntimePaths::global();
        // The default look selects the Sul rig, so this is the exact primary
        // load path `RiggedCharacter::load` follows at startup.
        let selected = CharacterAppearance::player_default();
        assert_eq!(selected.base_rig().glb, BASE_RIGS[0].glb);
        assert!(
            inspect_resolved(paths, selected.base_rig().glb).is_ok(),
            "the selected player rig must validate"
        );
        // The fallback is a real body, not a placeholder path: if the Sul rig
        // fails the player swaps to this instead of turning invisible.
        let fallback = inspect_resolved(paths, crate::character_rig::FALLBACK_RIG_PATH)
            .expect("fallback rig validates");
        assert_eq!(fallback.joints, 17);
        assert!(
            fallback
                .height_m
                .is_some_and(|height| (height - 1.8).abs() < 0.05),
            "fallback mannequin must be 1.80 m tall, got {:?}",
            fallback.height_m
        );
    }
}
