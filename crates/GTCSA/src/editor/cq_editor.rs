//! Chongqing CBD (`chongqing_cbd`) In-Game Map Editor (`--editor-cq`).
//!
//! Lets humans visually edit the live Chongqing map in a clean flat-lit
//! Hammer-style viewport:
//! - `[1]` **Building placements**: all lots from
//!   `assets/maps/chongqing_cbd/building_lots.json` (move, rotate, scale, place,
//!   delete)
//! - `[2]` **Ground height sculpt points**: radial terrain height deltas
//!   (`delta_y`, `radius_m`) applied on top of `terrain_y(x, z)`
//! - `[3]` **Props**: street kiosks, lantern arches, ad totems, granite
//!   planters, neon blade signs, streetlamps, bollards, benches, banyans
//! - `[4]` **Default vehicle spawns**: `police_car`, `tokyo_taxi`,
//!   `cyber_sedan`, `caiman_mrap`, `bearcat`
//! - `[5]` **Character spawns**: `player_spawn` + crowd NPC rigs
//! - `[6]` **Custom hero buildings**: style-preset landmark blockouts
//!   (`vermilion_cube`, `bayu_timber`, `glass_tower`, `neon_arcade`,
//!   `granite_podium`, `red_brick`)
//!
//! Pressing `F5` atomically saves edits directly into:
//! 1. `assets/maps/chongqing_cbd/cq_editor_overrides.json` (canonical JSON)
//! 2. `crates/GTCSA/src/city_chunks/cq_editor_gen.rs` (typed Rust constants)
//! 3. `assets/maps/chongqing_cbd/building_lots.json` (updated lot placements)

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::editor::atomic_write;
use crate::editor::runtime::{FLY_SPEED, FreeCamera, SNAP_METERS, SNAP_YAW, UNDO_DEPTH};
use engine_core::Aabb;
use engine_render::{AxisGizmo, DrawCmd, FlatGrid, FlatOverlays};

/// Canonical JSON overrides path for Chongqing CBD.
pub const CQ_OVERRIDES_REL: &str = "assets/maps/chongqing_cbd/cq_editor_overrides.json";
/// Live Chongqing lot meta file.
pub const CQ_LOTS_REL: &str = "assets/maps/chongqing_cbd/building_lots.json";
/// Auto-generated Rust module holding compiled CQ editor entities.
pub const CQ_GEN_RS_REL: &str = "crates/GTCSA/src/city_chunks/cq_editor_gen.rs";

/// Editable entity categories in the Chongqing map editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CqEditKind {
    Building,
    GroundHeight,
    Prop,
    VehicleSpawn,
    CharacterSpawn,
    CustomHero,
}

/// Active tool in the Hammer-style top toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CqTool {
    Select,
    Place(CqEditKind),
}

/// Clickable button actions for the Hammer-style top toolbar & bottom inspector bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarAction {
    ToolSelect,
    ToolKind(CqEditKind),
    PrevPreset,
    NextPreset,
    ToggleSnap,
    ToggleOrtho,
    Undo,
    Redo,
    Save,
    ExitToGame,
    NudgeXNeg,
    NudgeXPos,
    NudgeYUp,
    NudgeYDown,
    RotNeg,
    RotPos,
    ScaleUp,
    ScaleDown,
    Delete,
}

#[derive(Clone, Copy, Debug)]
pub struct ToolbarButton {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub label: &'static str,
    pub action: ToolbarAction,
    pub active: bool,
}

impl ToolbarButton {
    pub fn hit(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

impl CqEditKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Building => "building",
            Self::GroundHeight => "ground_height",
            Self::Prop => "prop",
            Self::VehicleSpawn => "vehicle_spawn",
            Self::CharacterSpawn => "character_spawn",
            Self::CustomHero => "custom_hero",
        }
    }

    pub fn palette(self) -> &'static [&'static str] {
        match self {
            Self::Building => &[
                "mid_rise_residential",
                "glass_curtain_wall_tower",
                "brutalist_financial_tower",
                "neon_cyber_arcade",
                "tong_lau_shophouse",
                "colonial_bank_colonnade",
            ],
            Self::GroundHeight => &["raise_bump", "flatten_pad", "ramp_slope", "pit_cut"],
            Self::Prop => &[
                "street_kiosk",
                "lantern_arch",
                "digital_ad_totem",
                "granite_planter",
                "neon_blade_sign",
                "street_lamp",
                "park_bench",
                "bollard_row",
            ],
            Self::VehicleSpawn => &[
                "police_car",
                "tokyo_taxi",
                "cyber_sedan",
                "caiman_mrap",
                "bearcat",
            ],
            Self::CharacterSpawn => &[
                "player_spawn",
                "npc_boxer",
                "npc_business_woman",
                "npc_hiker",
                "npc_man_tshirt",
                "npc_ninja",
                "npc_cyber_runner",
                "npc_silver_fox",
            ],
            Self::CustomHero => &[
                "vermilion_cube",
                "bayu_timber",
                "glass_tower",
                "neon_arcade",
                "granite_podium",
                "red_brick",
            ],
        }
    }

    pub fn tint(self) -> Vec3 {
        match self {
            Self::Building => Vec3::new(0.56, 0.64, 0.76),
            Self::GroundHeight => Vec3::new(0.32, 0.85, 0.42),
            Self::Prop => Vec3::new(0.95, 0.74, 0.28),
            Self::VehicleSpawn => Vec3::new(0.96, 0.46, 0.22),
            Self::CharacterSpawn => Vec3::new(0.86, 0.34, 0.90),
            Self::CustomHero => Vec3::new(0.92, 0.24, 0.22),
        }
    }
}

/// Persisted JSON format (`assets/maps/chongqing_cbd/cq_editor_overrides.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CqEditorOverrides {
    pub schema_version: u32,
    pub map: String,
    pub entries: Vec<CqOverrideEntry>,
    pub deleted_lots: Vec<String>,
}

/// One resolved CQ editor record.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CqOverrideEntry {
    pub id: String,
    pub kind: CqEditKind,
    pub preset: String,
    pub pos: [f32; 3],
    pub yaw_rad: f32,
    /// Building `(w, h, d)`, custom hero `(w, h, d)`, prop scale, or ground
    /// sculpt `[radius_m, delta_y, 0.0]`.
    pub size: [f32; 3],
    /// Original lot key `cx,cz,index` when editing an existing lot from
    /// `building_lots.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot_key: Option<String>,
}

/// Active gizmo handle being hovered or dragged with LMB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoHandle {
    MoveX,
    MoveY,
    MoveZ,
    RotX,
    RotY,
}

/// Live editable entity in the CQ map editor.
#[derive(Clone, Debug)]
pub struct CqEntity {
    pub id: String,
    pub kind: CqEditKind,
    pub preset: String,
    pub pos: Vec3,
    pub yaw: f32,
    /// Building/hero `(width, height, depth)`; ground sculpt `(radius, delta_y, 0)`.
    pub size: Vec3,
    /// Original baked transform so live world_draws can translate/rotate in real time!
    pub orig_pos: Vec3,
    pub orig_yaw: f32,
    pub orig_size: Vec3,
    pub lot_key: Option<String>,
    pub dirty: bool,
}

impl CqEntity {
    pub fn aabb(&self) -> Aabb {
        match self.kind {
            CqEditKind::Building | CqEditKind::CustomHero => {
                let (sin, cos) = self.yaw.sin_cos();
                let hx = self.size.x.abs() * 0.5;
                let hz = self.size.z.abs() * 0.5;
                let ex = hx * cos.abs() + hz * sin.abs();
                let ez = hx * sin.abs() + hz * cos.abs();
                let hy = (self.size.y.max(2.0) * 0.5).max(1.0);
                Aabb::from_center_half(
                    Vec3::new(self.pos.x, self.pos.y + hy, self.pos.z),
                    Vec3::new(ex.max(1.0), hy, ez.max(1.0)),
                )
            }
            CqEditKind::GroundHeight => {
                let r = self.size.x.max(2.0);
                let h = self.size.y.abs().max(0.8);
                Aabb::from_center_half(
                    Vec3::new(self.pos.x, self.pos.y + self.size.y * 0.5, self.pos.z),
                    Vec3::new(r, h * 0.5, r),
                )
            }
            CqEditKind::Prop => Aabb::from_center_half(
                self.pos + Vec3::Y * (self.size.y.max(1.0) * 0.5),
                Vec3::new(
                    self.size.x.max(0.8) * 0.5,
                    self.size.y.max(1.0) * 0.5,
                    self.size.z.max(0.8) * 0.5,
                ),
            ),
            CqEditKind::VehicleSpawn => {
                Aabb::from_center_half(self.pos + Vec3::Y * 0.85, Vec3::new(2.3, 0.9, 2.3))
            }
            CqEditKind::CharacterSpawn => {
                Aabb::from_center_half(self.pos + Vec3::Y * 0.95, Vec3::new(0.65, 0.95, 0.65))
            }
        }
    }

    pub fn proxy_model(&self) -> Mat4 {
        match self.kind {
            CqEditKind::Building | CqEditKind::CustomHero => {
                let h = self.size.y.max(2.0);
                Mat4::from_translation(Vec3::new(self.pos.x, self.pos.y + h * 0.5, self.pos.z))
                    * Mat4::from_rotation_y(self.yaw)
                    * Mat4::from_scale(Vec3::new(self.size.x.max(1.0), h, self.size.z.max(1.0)))
            }
            CqEditKind::GroundHeight => {
                let r = self.size.x.max(2.0);
                let h = self.size.y.abs().max(0.5);
                Mat4::from_translation(Vec3::new(
                    self.pos.x,
                    self.pos.y + self.size.y * 0.5,
                    self.pos.z,
                )) * Mat4::from_scale(Vec3::new(r * 2.0, h, r * 2.0))
            }
            CqEditKind::Prop => {
                let h = self.size.y.max(1.0);
                Mat4::from_translation(Vec3::new(self.pos.x, self.pos.y + h * 0.5, self.pos.z))
                    * Mat4::from_rotation_y(self.yaw)
                    * Mat4::from_scale(Vec3::new(self.size.x.max(0.8), h, self.size.z.max(0.8)))
            }
            CqEditKind::VehicleSpawn => {
                Mat4::from_translation(self.pos + Vec3::Y * 0.85)
                    * Mat4::from_rotation_y(self.yaw)
                    * Mat4::from_scale(Vec3::new(4.4, 1.5, 2.0))
            }
            CqEditKind::CharacterSpawn => {
                Mat4::from_translation(self.pos + Vec3::Y * 0.95)
                    * Mat4::from_rotation_y(self.yaw)
                    * Mat4::from_scale(Vec3::new(0.8, 1.9, 0.8))
            }
        }
    }
}

#[derive(Clone)]
struct CqSnapshot {
    entities: BTreeMap<String, CqEntity>,
    deleted_lots: BTreeSet<String>,
    selection: Option<String>,
}

/// Interactive Chongqing Map Editor runtime.
pub struct CqEditorRuntime {
    pub entities: BTreeMap<String, CqEntity>,
    pub deleted_lots: BTreeSet<String>,
    pub lots_path: PathBuf,
    pub overrides_path: PathBuf,
    pub gen_rs_path: PathBuf,
    pub camera: FreeCamera,
    pub active: bool,
    pub snap_meters: f32,
    pub snap_yaw: f32,
    pub selection: Option<String>,
    pub tool: CqTool,
    pub place_kind: CqEditKind,
    pub palette_index: usize,
    pub dirty: bool,
    next_seq: u32,
    undo: Vec<CqSnapshot>,
    redo: Vec<CqSnapshot>,
    status: String,
    ground_y_ref: f32,
}

impl CqEditorRuntime {
    /// Opens the Chongqing editor centered on Jiefangbei Monument (`352.8, 81.2, 696.7`).
    pub fn load() -> Result<Self, String> {
        let lots_path = crate::runtime_paths::asset_path(CQ_LOTS_REL);
        let overrides_path = crate::runtime_paths::asset_path(CQ_OVERRIDES_REL);
        let gen_rs_path = PathBuf::from(CQ_GEN_RS_REL);

        let mut entities = BTreeMap::new();
        let mut deleted_lots = BTreeSet::new();

        // Load the LIVE reconciled Chongqing building lots (matches the actual
        // rendered 3D buildings on screen — NOT the raw un-reconciled OSM file!).
        let lots_doc = crate::city_chunks::geography_cq::lots();

        let mut lot_count = 0usize;
        for chunk in &lots_doc.chunks {
            let coord = chunk.coord();
            for (idx, row) in chunk.lots.iter().enumerate() {
                // Skip removed/replaced ghost block #139 (Hongyadong 12F replaces it).
                if row.osm_id == Some(939_578_294) {
                    continue;
                }
                let id = format!("cq_lot:{}:{}:{idx}", coord.cx, coord.cz);
                let base_y = crate::city_chunks::geography_cq::lot_base_y(row);
                let height = crate::city_chunks::geography_cq::lot_height(row).max(4.0);
                entities.insert(
                    id.clone(),
                    CqEntity {
                        id: id.clone(),
                        kind: CqEditKind::Building,
                        preset: row.archetype.clone(),
                        pos: Vec3::new(row.center[0], base_y, row.center[1]),
                        yaw: row.yaw_rad,
                        size: Vec3::new(row.size[0], height, row.size[1]),
                        orig_pos: Vec3::new(row.center[0], base_y, row.center[1]),
                        orig_yaw: row.yaw_rad,
                        orig_size: Vec3::new(row.size[0], height, row.size[1]),
                        lot_key: Some(format!("{},{},{idx}", coord.cx, coord.cz)),
                        dirty: false,
                    },
                );
                lot_count += 1;
            }
        }

        // Seed selectable entries for the real custom landmarks rendered in-world.
        let landmark_seeds: [(&str, &str, Vec3, f32, Vec3); 3] = [
            (
                "cq_hero:jiefangbei_monument",
                "granite_podium",
                Vec3::new(
                    352.8,
                    crate::city_chunks::geography_cq::terrain_y(352.8, 696.7),
                    696.7,
                ),
                0.0,
                Vec3::new(14.0, 27.5, 14.0),
            ),
            (
                "cq_hero:hongyadong_12f",
                "bayu_timber",
                Vec3::new(544.84, 24.0, 147.37),
                0.0,
                Vec3::new(62.0, 44.0, 32.0),
            ),
            (
                "cq_hero:chongqing_art_museum",
                "vermilion_cube",
                Vec3::new(
                    268.0,
                    crate::city_chunks::geography_cq::terrain_y(268.0, 746.0),
                    746.0,
                ),
                0.0,
                Vec3::new(42.0, 24.0, 36.0),
            ),
        ];
        for (id, style, pos, yaw, size) in landmark_seeds {
            if !entities.contains_key(id) {
                entities.insert(
                    id.into(),
                    CqEntity {
                        id: id.into(),
                        kind: CqEditKind::CustomHero,
                        preset: style.into(),
                        pos,
                        yaw,
                        size,
                        orig_pos: pos,
                        orig_yaw: yaw,
                        orig_size: size,
                        lot_key: None,
                        dirty: false,
                    },
                );
            }
        }

        // Apply saved overrides if present
        let mut override_count = 0usize;
        if overrides_path.exists() {
            if let Ok(text) = std::fs::read_to_string(&overrides_path) {
                if let Ok(ov) = serde_json::from_str::<CqEditorOverrides>(&text) {
                    for del in ov.deleted_lots {
                        entities.remove(&del);
                        deleted_lots.insert(del);
                    }
                    for entry in ov.entries {
                        let orig = entities.get(&entry.id);
                        let orig_pos = orig
                            .map(|e| e.orig_pos)
                            .unwrap_or(Vec3::from_array(entry.pos));
                        let orig_yaw = orig.map(|e| e.orig_yaw).unwrap_or(entry.yaw_rad);
                        let orig_size = orig
                            .map(|e| e.orig_size)
                            .unwrap_or(Vec3::from_array(entry.size));
                        entities.insert(
                            entry.id.clone(),
                            CqEntity {
                                id: entry.id,
                                kind: entry.kind,
                                preset: entry.preset,
                                pos: Vec3::from_array(entry.pos),
                                yaw: entry.yaw_rad,
                                size: Vec3::from_array(entry.size),
                                orig_pos,
                                orig_yaw,
                                orig_size,
                                lot_key: entry.lot_key,
                                dirty: false,
                            },
                        );
                        override_count += 1;
                    }
                }
            }
        }

        // Seed default player spawn marker if none saved yet so humans see it immediately
        if !entities.contains_key("cq_char:player_spawn") {
            let py = crate::city_chunks::geography_cq::terrain_y(352.8, 708.8);
            entities.insert(
                "cq_char:player_spawn".into(),
                CqEntity {
                    id: "cq_char:player_spawn".into(),
                    kind: CqEditKind::CharacterSpawn,
                    preset: "player_spawn".into(),
                    pos: Vec3::new(352.8, if py.is_finite() { py } else { 81.2 }, 708.8),
                    yaw: 0.0,
                    size: Vec3::new(0.8, 1.9, 0.8),
                    orig_pos: Vec3::new(352.8, if py.is_finite() { py } else { 81.2 }, 708.8),
                    orig_yaw: 0.0,
                    orig_size: Vec3::new(0.8, 1.9, 0.8),
                    lot_key: None,
                    dirty: false,
                },
            );
        }

        // Camera overlooking Jiefangbei CBD -> Hongyadong corridor
        let mut camera = FreeCamera::default();
        camera.pos = Vec3::new(352.8, 148.0, 795.0);
        camera.yaw = 0.0;
        camera.pitch = -0.58;
        camera.speed = FLY_SPEED * 2.2;

        Ok(Self {
            entities,
            deleted_lots,
            lots_path,
            overrides_path,
            gen_rs_path,
            camera,
            active: true,
            snap_meters: SNAP_METERS,
            snap_yaw: SNAP_YAW,
            selection: None,
            tool: CqTool::Select,
            place_kind: CqEditKind::Building,
            palette_index: 0,
            dirty: false,
            next_seq: 1,
            undo: Vec::new(),
            redo: Vec::new(),
            status: format!(
                "CQ editor ready: {lot_count} lots, {override_count} saved edits (F5 saves meta + .rs)"
            ),
            ground_y_ref: 81.0,
        })
    }

    pub fn selected(&self) -> Option<&CqEntity> {
        self.selection
            .as_deref()
            .and_then(|id| self.entities.get(id))
    }

    pub fn poke_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
    }

    fn snapshot(&self) -> CqSnapshot {
        CqSnapshot {
            entities: self.entities.clone(),
            deleted_lots: self.deleted_lots.clone(),
            selection: self.selection.clone(),
        }
    }

    fn push_undo(&mut self) {
        self.undo.push(self.snapshot());
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(snap) = self.undo.pop() else {
            self.status = "nothing to undo".into();
            return false;
        };
        self.redo.push(self.snapshot());
        self.entities = snap.entities;
        self.deleted_lots = snap.deleted_lots;
        self.selection = snap.selection;
        self.dirty = true;
        self.status = "undo".into();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.redo.pop() else {
            self.status = "nothing to redo".into();
            return false;
        };
        self.undo.push(self.snapshot());
        self.entities = snap.entities;
        self.deleted_lots = snap.deleted_lots;
        self.selection = snap.selection;
        self.dirty = true;
        self.status = "redo".into();
        true
    }

    pub fn set_place_kind(&mut self, kind: CqEditKind) {
        self.tool = CqTool::Place(kind);
        self.place_kind = kind;
        self.palette_index = 0;
        self.status = format!(
            "place tool: {} ({}) — LMB on map to place",
            kind.label(),
            kind.palette()[0]
        );
    }

    pub fn set_select_tool(&mut self) {
        self.tool = CqTool::Select;
        self.status = "select tool — LMB on any building/prop/spawn to select".into();
    }

    pub fn cycle_palette(&mut self) {
        let pal = self.place_kind.palette();
        self.palette_index = (self.palette_index + 1) % pal.len();
        self.status = format!("preset: {}", pal[self.palette_index]);
    }

    pub fn cycle_palette_prev(&mut self) {
        let pal = self.place_kind.palette();
        self.palette_index = (self.palette_index + pal.len() - 1) % pal.len();
        self.status = format!("preset: {}", pal[self.palette_index]);
    }

    pub fn current_preset(&self) -> &'static str {
        let pal = self.place_kind.palette();
        pal[self.palette_index % pal.len()]
    }

    /// World-space ray passing through physical pixel `(cursor_px.0, cursor_px.1)`.
    pub fn cursor_ray(&self, cursor_px: (f32, f32), w: f32, h: f32) -> (Vec3, Vec3) {
        let aspect = (w / h.max(1.0)).max(0.01);
        let (view, proj) = self.camera.view_proj(aspect);
        let inv = (proj * view).inverse();
        let ndc_x = (cursor_px.0 / w.max(1.0)) * 2.0 - 1.0;
        let ndc_y = 1.0 - (cursor_px.1 / h.max(1.0)) * 2.0;
        let unproject = |z: f32| {
            let p = inv * glam::Vec4::new(ndc_x, ndc_y, z, 1.0);
            p.truncate() / p.w
        };
        let near = unproject(0.0);
        let far = unproject(1.0);
        (near, (far - near).normalize_or_zero())
    }

    /// Selects the entity hit by a ray through the mouse cursor using exact
    /// oriented bounding box (OBB) intersection matching `geography_cq::lot_footprints`.
    /// Returns `Some(id)` when hit; never creates or modifies entities.
    pub fn select_at_cursor(&mut self, cursor_px: (f32, f32), w: f32, h: f32) -> Option<String> {
        let (origin, dir) = self.cursor_ray(cursor_px, w, h);
        let mut best: Option<(f32, String)> = None;
        for (id, ent) in &self.entities {
            if let Some(t) = ray_obb(origin, dir, ent) {
                if best.as_ref().is_none_or(|(bt, _)| t < *bt) {
                    best = Some((t, id.clone()));
                }
            }
        }
        if let Some((_, id)) = best {
            self.selection = Some(id.clone());
            self.status = format!("selected {id}");
            Some(id)
        } else {
            self.selection = None;
            self.status = "no entity under cursor".into();
            None
        }
    }

    /// Commits a single undo snapshot at the start of a mouse gizmo drag.
    pub fn begin_drag_undo(&mut self) {
        self.push_undo();
    }

    /// Screen-space hit test against the selected entity's RGB 3-axis arrows and X/Y rotator rings.
    pub fn hit_gizmo_handle(&self, cursor_px: (f32, f32), w: f32, h: f32) -> Option<GizmoHandle> {
        let ent = self.selected()?;
        let aspect = (w / h.max(1.0)).max(0.01);
        let (view, proj) = self.camera.view_proj(aspect);
        let vp = proj * view;
        let project = |wp: Vec3| -> Option<(f32, f32)> {
            let clip = vp * glam::Vec4::new(wp.x, wp.y, wp.z, 1.0);
            if clip.w <= 0.1 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            Some(((ndc.x * 0.5 + 0.5) * w, (0.5 - ndc.y * 0.5) * h))
        };
        let c = Self::obb_corners(ent);
        let origin = (c[0] + c[6]) * 0.5;
        let dist = (origin - self.camera.pos).length().max(10.0);
        let axis_len = (dist * 0.18).clamp(8.0, 32.0);
        let ring_r = axis_len * 0.72;
        let (mx, my) = cursor_px;

        let mut best: Option<(f32, GizmoHandle)> = None;
        let mut consider = |d: f32, handle: GizmoHandle| {
            if d < 18.0 && best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                best = Some((d, handle));
            }
        };

        // 3 RGB mover arrows (check tip-heavy segment first so arrows win near center).
        for (dir, handle) in [
            (Vec3::X, GizmoHandle::MoveX),
            (Vec3::Y, GizmoHandle::MoveY),
            (Vec3::Z, GizmoHandle::MoveZ),
        ] {
            if let (Some((x0, y0)), Some((x1, y1))) = (
                project(origin + dir * (axis_len * 0.2)),
                project(origin + dir * axis_len),
            ) {
                consider(point_to_seg_dist(mx, my, x0, y0, x1, y1), handle);
            }
        }

        // X (YZ plane) and Y (XZ plane) circular rotator rings.
        let segs = 36usize;
        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            if let (Some((x0, y0)), Some((x1, y1))) = (
                project(origin + Vec3::new(0.0, s0 * ring_r, c0 * ring_r)),
                project(origin + Vec3::new(0.0, s1 * ring_r, c1 * ring_r)),
            ) {
                consider(point_to_seg_dist(mx, my, x0, y0, x1, y1), GizmoHandle::RotX);
            }
            if let (Some((x0, y0)), Some((x1, y1))) = (
                project(origin + Vec3::new(c0 * ring_r, 0.0, s0 * ring_r)),
                project(origin + Vec3::new(c1 * ring_r, 0.0, s1 * ring_r)),
            ) {
                consider(point_to_seg_dist(mx, my, x0, y0, x1, y1), GizmoHandle::RotY);
            }
        }

        best.map(|(_, h)| h)
    }

    /// Applies one frame of mouse dragging to the active gizmo handle.
    pub fn drag_gizmo(&mut self, handle: GizmoHandle, dx_px: f32, dy_px: f32, w: f32, h: f32) {
        let Some(id) = self.selection.clone() else {
            return;
        };
        let aspect = (w / h.max(1.0)).max(0.01);
        let (view, proj) = self.camera.view_proj(aspect);
        let vp = proj * view;
        let project = |wp: Vec3| -> Option<(f32, f32)> {
            let clip = vp * glam::Vec4::new(wp.x, wp.y, wp.z, 1.0);
            if clip.w <= 0.1 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            Some(((ndc.x * 0.5 + 0.5) * w, (0.5 - ndc.y * 0.5) * h))
        };
        let Some(ent) = self.entities.get_mut(&id) else {
            return;
        };
        let c = Self::obb_corners(ent);
        let origin = (c[0] + c[6]) * 0.5;
        let dist = (origin - self.camera.pos).length().max(10.0);

        match handle {
            GizmoHandle::MoveX | GizmoHandle::MoveY | GizmoHandle::MoveZ => {
                let axis = match handle {
                    GizmoHandle::MoveX => Vec3::X,
                    GizmoHandle::MoveY => Vec3::Y,
                    _ => Vec3::Z,
                };
                if let (Some((x0, y0)), Some((x1, y1))) =
                    (project(origin), project(origin + axis * 5.0))
                {
                    let sx = x1 - x0;
                    let sy = y1 - y0;
                    let slen2 = (sx * sx + sy * sy).max(1.0);
                    // Exact metres-per-pixel along this axis direction on screen.
                    let amount = ((dx_px * sx + dy_px * sy) / slen2) * 5.0;
                    if ent.kind == CqEditKind::GroundHeight && handle == GizmoHandle::MoveY {
                        ent.size.y += amount;
                    } else {
                        ent.pos += axis * amount;
                    }
                    ent.dirty = true;
                    self.dirty = true;
                    self.status = format!(
                        "drag {id} -> ({:.1}, {:.1}, {:.1})",
                        ent.pos.x, ent.pos.y, ent.pos.z
                    );
                } else {
                    let scale = dist * 0.0025;
                    ent.pos += axis * (dx_px * scale);
                    ent.dirty = true;
                    self.dirty = true;
                }
            }
            GizmoHandle::RotX | GizmoHandle::RotY => {
                ent.yaw += dx_px * 0.01;
                ent.dirty = true;
                self.dirty = true;
                self.status = format!("rotate {id} -> {:.1} deg", ent.yaw.to_degrees());
            }
        }
    }

    /// World-space 8 oriented box corners for the selection wireframe.
    pub fn obb_corners(ent: &CqEntity) -> [Vec3; 8] {
        let (hx, hy, hz) = match ent.kind {
            CqEditKind::Building | CqEditKind::CustomHero => (
                ent.size.x.max(1.0) * 0.5,
                ent.size.y.max(2.0) * 0.5,
                ent.size.z.max(1.0) * 0.5,
            ),
            CqEditKind::GroundHeight => (
                ent.size.x.max(2.0),
                ent.size.y.abs().max(0.8) * 0.5,
                ent.size.x.max(2.0),
            ),
            CqEditKind::Prop => (
                ent.size.x.max(0.8) * 0.5,
                ent.size.y.max(1.0) * 0.5,
                ent.size.z.max(0.8) * 0.5,
            ),
            CqEditKind::VehicleSpawn => (2.2, 0.75, 1.0),
            CqEditKind::CharacterSpawn => (0.4, 0.95, 0.4),
        };
        let center = match ent.kind {
            CqEditKind::GroundHeight => {
                Vec3::new(ent.pos.x, ent.pos.y + ent.size.y * 0.5, ent.pos.z)
            }
            _ => Vec3::new(ent.pos.x, ent.pos.y + hy, ent.pos.z),
        };
        // Exact inverse of `geography_cq::local_point`:
        // `(cx + lx*cos_y - lz*sin_y, cz + lx*sin_y + lz*cos_y)`
        let (sy, cy) = ent.yaw.sin_cos();
        let rx = Vec3::new(cy, 0.0, sy);
        let rz = Vec3::new(-sy, 0.0, cy);
        let ry = Vec3::Y;
        [
            center - rx * hx - ry * hy - rz * hz,
            center + rx * hx - ry * hy - rz * hz,
            center + rx * hx - ry * hy + rz * hz,
            center - rx * hx - ry * hy + rz * hz,
            center - rx * hx + ry * hy - rz * hz,
            center + rx * hx + ry * hy - rz * hz,
            center + rx * hx + ry * hy + rz * hz,
            center - rx * hx + ry * hy + rz * hz,
        ]
    }

    /// Places the active preset directly where the mouse cursor meets the ground.
    pub fn place_at_cursor(&mut self, cursor_px: (f32, f32), w: f32, h: f32) -> Option<String> {
        let (origin, dir) = self.cursor_ray(cursor_px, w, h);
        let hit = if dir.y.abs() > 1e-4 {
            let t = (self.ground_y_ref - origin.y) / dir.y;
            if t > 0.0 && t < 2000.0 {
                origin + dir * t
            } else {
                origin + dir * 40.0
            }
        } else {
            origin + dir * 40.0
        };
        let gy = crate::city_chunks::geography_cq::terrain_y(hit.x, hit.z);
        let y = if gy.is_finite() { gy } else { hit.y };
        let pos = self.snap_pos(Vec3::new(hit.x, y, hit.z));
        self.ground_y_ref = y;
        self.place_at_world_pos(pos)
    }

    fn place_at_world_pos(&mut self, pos: Vec3) -> Option<String> {
        let kind = self.place_kind;
        let preset = self.current_preset().to_string();
        let id = format!("cq_{}_{:04}", kind.label(), self.next_seq);
        self.next_seq += 1;
        let size = match kind {
            CqEditKind::Building => Vec3::new(22.0, 48.0, 22.0),
            CqEditKind::GroundHeight => Vec3::new(14.0, 3.0, 0.0),
            CqEditKind::Prop => match preset.as_str() {
                "lantern_arch" => Vec3::new(14.0, 6.2, 0.8),
                "street_kiosk" => Vec3::new(3.2, 3.1, 4.4),
                "digital_ad_totem" => Vec3::new(1.2, 3.2, 1.8),
                "granite_planter" => Vec3::new(2.2, 0.8, 3.4),
                "neon_blade_sign" => Vec3::new(0.8, 5.2, 1.4),
                _ => Vec3::new(1.6, 2.4, 1.6),
            },
            CqEditKind::VehicleSpawn => Vec3::new(4.4, 1.5, 2.0),
            CqEditKind::CharacterSpawn => Vec3::new(0.8, 1.9, 0.8),
            CqEditKind::CustomHero => Vec3::new(28.0, 36.0, 24.0),
        };
        self.push_undo();
        self.entities.insert(
            id.clone(),
            CqEntity {
                id: id.clone(),
                kind,
                preset: preset.clone(),
                pos,
                yaw: self.snap_angle(self.camera.yaw),
                size,
                orig_pos: pos,
                orig_yaw: self.snap_angle(self.camera.yaw),
                orig_size: size,
                lot_key: None,
                dirty: true,
            },
        );
        self.selection = Some(id.clone());
        self.dirty = true;
        self.status = format!(
            "placed {} ({preset}) at ({:.1}, {:.1}, {:.1})",
            id, pos.x, pos.y, pos.z
        );
        Some(id)
    }

    fn snap_pos(&self, p: Vec3) -> Vec3 {
        if self.snap_meters > 0.0 {
            let s = self.snap_meters;
            Vec3::new(
                (p.x / s).round() * s,
                (p.y / s).round() * s,
                (p.z / s).round() * s,
            )
        } else {
            p
        }
    }

    fn snap_angle(&self, y: f32) -> f32 {
        if self.snap_yaw > 0.0 {
            (y / self.snap_yaw).round() * self.snap_yaw
        } else {
            y
        }
    }

    pub fn select_next(&mut self) -> Option<String> {
        let ids: Vec<String> = self.entities.keys().cloned().collect();
        if ids.is_empty() {
            return None;
        }
        let next = match self.selection.as_deref() {
            Some(cur) => {
                let idx = ids.iter().position(|id| id == cur).unwrap_or(0);
                ids[(idx + 1) % ids.len()].clone()
            }
            None => ids[0].clone(),
        };
        self.selection = Some(next.clone());
        self.status = format!("selected {next}");
        Some(next)
    }

    pub fn select_under_crosshair(&mut self, aspect: f32) -> Option<String> {
        let (origin, dir) = self.camera.center_ray(aspect);
        let mut best: Option<(f32, String)> = None;
        for (id, ent) in &self.entities {
            if let Some(t) = ray_aabb(origin, dir, ent.aabb()) {
                if best.as_ref().is_none_or(|(bt, _)| t < *bt) {
                    best = Some((t, id.clone()));
                }
            }
        }
        if let Some((_, id)) = best {
            self.selection = Some(id.clone());
            self.status = format!("selected {id}");
            Some(id)
        } else {
            self.selection = None;
            self.status = "no hit under crosshair".into();
            None
        }
    }

    pub fn place_under_crosshair(&mut self, aspect: f32) -> Option<String> {
        let hit = self
            .camera
            .ground_point(aspect, self.ground_y_ref)
            .unwrap_or(self.camera.pos + self.camera.forward() * 30.0);
        let gy = crate::city_chunks::geography_cq::terrain_y(hit.x, hit.z);
        let y = if gy.is_finite() { gy } else { hit.y };
        let pos = self.snap_pos(Vec3::new(hit.x, y, hit.z));
        self.ground_y_ref = y;

        let kind = self.place_kind;
        let pal = kind.palette();
        let preset = pal[self.palette_index % pal.len()].to_string();

        let id = format!("cq_{}_{:04}", kind.label(), self.next_seq);
        self.next_seq += 1;

        let size = match kind {
            CqEditKind::Building => Vec3::new(22.0, 48.0, 22.0),
            CqEditKind::GroundHeight => Vec3::new(14.0, 3.0, 0.0),
            CqEditKind::Prop => match preset.as_str() {
                "lantern_arch" => Vec3::new(14.0, 6.2, 0.8),
                "street_kiosk" => Vec3::new(3.2, 3.1, 4.4),
                "digital_ad_totem" => Vec3::new(1.2, 3.2, 1.8),
                "granite_planter" => Vec3::new(2.2, 0.8, 3.4),
                "neon_blade_sign" => Vec3::new(0.8, 5.2, 1.4),
                _ => Vec3::new(1.6, 2.4, 1.6),
            },
            CqEditKind::VehicleSpawn => Vec3::new(4.4, 1.5, 2.0),
            CqEditKind::CharacterSpawn => Vec3::new(0.8, 1.9, 0.8),
            CqEditKind::CustomHero => Vec3::new(28.0, 36.0, 24.0),
        };

        self.push_undo();
        self.entities.insert(
            id.clone(),
            CqEntity {
                id: id.clone(),
                kind,
                preset: preset.clone(),
                pos,
                yaw: self.snap_angle(self.camera.yaw),
                size,
                orig_pos: pos,
                orig_yaw: self.snap_angle(self.camera.yaw),
                orig_size: size,
                lot_key: None,
                dirty: true,
            },
        );
        self.selection = Some(id.clone());
        self.dirty = true;
        self.status = format!(
            "placed {} ({preset}) at ({:.1}, {:.1}, {:.1})",
            id, pos.x, pos.y, pos.z
        );
        Some(id)
    }

    pub fn nudge_selected(&mut self, delta: Vec3) -> bool {
        let snap_m = self.snap_meters;
        let Some(id) = self.selection.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(ent) = self.entities.get_mut(&id) {
            if ent.kind == CqEditKind::GroundHeight && delta.y.abs() > 1e-4 {
                ent.size.y += delta.y;
                ent.dirty = true;
                self.dirty = true;
                self.status = format!(
                    "ground delta_y = {:.2} m (radius {:.1} m)",
                    ent.size.y, ent.size.x
                );
                return true;
            }
            let p = ent.pos + delta;
            ent.pos = if snap_m > 0.0 {
                Vec3::new(
                    (p.x / snap_m).round() * snap_m,
                    (p.y / snap_m).round() * snap_m,
                    (p.z / snap_m).round() * snap_m,
                )
            } else {
                p
            };
            ent.dirty = true;
            self.dirty = true;
            self.status = format!(
                "moved {id} -> ({:.1}, {:.1}, {:.1})",
                ent.pos.x, ent.pos.y, ent.pos.z
            );
            true
        } else {
            false
        }
    }

    pub fn rotate_selected(&mut self, delta_rad: f32) -> bool {
        let snap_y = self.snap_yaw;
        let Some(id) = self.selection.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(ent) = self.entities.get_mut(&id) {
            let y = ent.yaw + delta_rad;
            ent.yaw = if snap_y > 0.0 {
                (y / snap_y).round() * snap_y
            } else {
                y
            };
            ent.dirty = true;
            self.dirty = true;
            self.status = format!("rotated {id} -> {:.1} deg", ent.yaw.to_degrees());
            true
        } else {
            false
        }
    }

    pub fn scale_selected(&mut self, factor: f32) -> bool {
        let Some(id) = self.selection.clone() else {
            return false;
        };
        self.push_undo();
        if let Some(ent) = self.entities.get_mut(&id) {
            if ent.kind == CqEditKind::GroundHeight {
                ent.size.x = (ent.size.x * factor).clamp(2.0, 120.0);
                ent.dirty = true;
                self.dirty = true;
                self.status = format!(
                    "ground radius = {:.1} m (delta_y {:.2} m)",
                    ent.size.x, ent.size.y
                );
                return true;
            }
            ent.size = (ent.size * factor).clamp(Vec3::splat(0.3), Vec3::new(260.0, 420.0, 260.0));
            ent.dirty = true;
            self.dirty = true;
            self.status = format!(
                "scaled {id} -> ({:.1}, {:.1}, {:.1})",
                ent.size.x, ent.size.y, ent.size.z
            );
            true
        } else {
            false
        }
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selection.take() else {
            return false;
        };
        self.push_undo();
        if let Some(ent) = self.entities.remove(&id) {
            if ent.lot_key.is_some() {
                self.deleted_lots.insert(id.clone());
            }
            self.dirty = true;
            self.status = format!("deleted {id}");
            true
        } else {
            false
        }
    }

    /// Saves atomically to:
    /// 1. `assets/maps/chongqing_cbd/cq_editor_overrides.json`
    /// 2. `crates/GTCSA/src/city_chunks/cq_editor_gen.rs`
    /// 3. `assets/maps/chongqing_cbd/building_lots.json` (syncs moved/scaled/deleted/new lots)
    pub fn save_all(&mut self) -> Result<String, String> {
        let mut entries: Vec<CqOverrideEntry> = Vec::new();
        for ent in self.entities.values() {
            if ent.dirty || ent.lot_key.is_none() {
                entries.push(CqOverrideEntry {
                    id: ent.id.clone(),
                    kind: ent.kind,
                    preset: ent.preset.clone(),
                    pos: [ent.pos.x, ent.pos.y, ent.pos.z],
                    yaw_rad: ent.yaw,
                    size: [ent.size.x, ent.size.y, ent.size.z],
                    lot_key: ent.lot_key.clone(),
                });
            }
        }
        let overrides = CqEditorOverrides {
            schema_version: 1,
            map: "chongqing_cbd".into(),
            entries,
            deleted_lots: self.deleted_lots.iter().cloned().collect(),
        };
        let json = serde_json::to_string_pretty(&overrides)
            .map_err(|e| format!("serialize overrides: {e}"))?;
        atomic_write(&self.overrides_path, &format!("{json}\n"))?;

        // Emit typed Rust source module
        let rs = render_cq_gen_rs(&overrides);
        atomic_write(&self.gen_rs_path, &rs)?;

        // Sync building lot edits back to real `building_lots.json`
        let updated_lots = sync_building_lots(&self.lots_path, &self.entities, &self.deleted_lots)?;

        for ent in self.entities.values_mut() {
            ent.dirty = false;
        }
        self.dirty = false;
        let msg = format!(
            "SAVED {} overrides -> cq_editor_overrides.json + cq_editor_gen.rs ({updated_lots} lots synced)",
            overrides.entries.len()
        );
        self.status = msg.clone();
        Ok(msg)
    }

    /// Marker draws layered on top of the **real textured CQ world**:
    /// keeps baked buildings and real landmarks visually intact (selected
    /// entities use the crisp wireframe + RGB 3-axis mover + X/Y rotator gizmo
    /// instead of covering the building with an opaque box).
    pub fn textured_overlay_draws(&self, mesh_id: usize, material_id: usize) -> Vec<DrawCmd> {
        let mut draws = Vec::with_capacity(self.entities.len() / 2 + 16);
        for (id, ent) in &self.entities {
            // Never draw an opaque box over the real 3D Monument / Hongyadong / Art Museum.
            if matches!(
                id.as_str(),
                "cq_hero:jiefangbei_monument"
                    | "cq_hero:hongyadong_12f"
                    | "cq_hero:chongqing_art_museum"
            ) {
                continue;
            }
            let show = ent.dirty || ent.lot_key.is_none() || ent.kind != CqEditKind::Building;
            if !show {
                continue;
            }
            let tint = if ent.dirty {
                ent.kind.tint().lerp(Vec3::new(0.22, 0.98, 0.72), 0.45)
            } else {
                ent.kind.tint()
            };
            draws.push(DrawCmd {
                mesh_id,
                material_id,
                model: ent.proxy_model(),
                tint,
                snow_weight: 0.0,
                cast_shadow: false,
            });
        }
        draws
    }

    /// Clickable top Hammer toolbar buttons laid out in physical pixels.
    pub fn toolbar_buttons(&self, _w: f32, px: impl Fn(f32) -> f32) -> Vec<ToolbarButton> {
        let mut out = Vec::new();
        let mut x = px(10.0);
        let y = px(8.0);
        let h = px(28.0);
        let gap = px(4.0);
        let defs: [(&'static str, f32, ToolbarAction, bool, f32); 15] = [
            (
                "Select",
                58.0,
                ToolbarAction::ToolSelect,
                self.tool == CqTool::Select,
                0.0,
            ),
            (
                "Build",
                50.0,
                ToolbarAction::ToolKind(CqEditKind::Building),
                self.tool == CqTool::Place(CqEditKind::Building),
                0.0,
            ),
            (
                "Ground",
                58.0,
                ToolbarAction::ToolKind(CqEditKind::GroundHeight),
                self.tool == CqTool::Place(CqEditKind::GroundHeight),
                0.0,
            ),
            (
                "Prop",
                46.0,
                ToolbarAction::ToolKind(CqEditKind::Prop),
                self.tool == CqTool::Place(CqEditKind::Prop),
                0.0,
            ),
            (
                "Vehicle",
                58.0,
                ToolbarAction::ToolKind(CqEditKind::VehicleSpawn),
                self.tool == CqTool::Place(CqEditKind::VehicleSpawn),
                0.0,
            ),
            (
                "Char",
                46.0,
                ToolbarAction::ToolKind(CqEditKind::CharacterSpawn),
                self.tool == CqTool::Place(CqEditKind::CharacterSpawn),
                0.0,
            ),
            (
                "Hero",
                46.0,
                ToolbarAction::ToolKind(CqEditKind::CustomHero),
                self.tool == CqTool::Place(CqEditKind::CustomHero),
                10.0,
            ),
            ("<", 24.0, ToolbarAction::PrevPreset, false, 0.0),
            (">", 24.0, ToolbarAction::NextPreset, false, 10.0),
            (
                "Snap",
                46.0,
                ToolbarAction::ToggleSnap,
                self.snap_meters > 0.0,
                0.0,
            ),
            (
                "Ortho",
                50.0,
                ToolbarAction::ToggleOrtho,
                self.camera.ortho,
                0.0,
            ),
            ("Undo", 46.0, ToolbarAction::Undo, false, 0.0),
            ("Redo", 46.0, ToolbarAction::Redo, false, 0.0),
            (
                if self.dirty { "Save*" } else { "Save" },
                52.0,
                ToolbarAction::Save,
                self.dirty,
                0.0,
            ),
            ("Play", 46.0, ToolbarAction::ExitToGame, false, 0.0),
        ];
        for (label, bw, action, active, extra_gap) in defs {
            let w = px(bw);
            out.push(ToolbarButton {
                x,
                y,
                w,
                h,
                label,
                action,
                active,
            });
            x += w + gap + px(extra_gap);
        }
        out
    }

    /// Clickable bottom inspector action buttons.
    pub fn inspector_buttons(&self, h_screen: f32, px: impl Fn(f32) -> f32) -> Vec<ToolbarButton> {
        let mut out = Vec::new();
        if self.selected().is_none() {
            return out;
        }
        let mut x = px(10.0);
        let y = h_screen - px(38.0);
        let h = px(26.0);
        let gap = px(4.0);
        let mut push = |label: &'static str, bw: f32, action: ToolbarAction| {
            let w = px(bw);
            out.push(ToolbarButton {
                x,
                y,
                w,
                h,
                label,
                action,
                active: false,
            });
            x += w + gap;
        };
        push("<- X", 44.0, ToolbarAction::NudgeXNeg);
        push("X ->", 44.0, ToolbarAction::NudgeXPos);
        push("Up +Y", 50.0, ToolbarAction::NudgeYUp);
        push("Dn -Y", 50.0, ToolbarAction::NudgeYDown);
        push("Rot-", 44.0, ToolbarAction::RotNeg);
        push("Rot+", 44.0, ToolbarAction::RotPos);
        push("Size+", 48.0, ToolbarAction::ScaleUp);
        push("Size-", 48.0, ToolbarAction::ScaleDown);
        push("Delete", 56.0, ToolbarAction::Delete);
        out
    }

    pub fn draws(&self, mesh_id: usize, material_id: usize) -> Vec<DrawCmd> {
        let mut draws = Vec::with_capacity(self.entities.len());
        for (id, ent) in &self.entities {
            let selected = self.selection.as_deref() == Some(id.as_str());
            let mut tint = ent.kind.tint();
            if selected {
                tint = Vec3::new(1.0, 0.90, 0.25);
            } else if ent.dirty {
                tint = tint.lerp(Vec3::new(0.25, 0.98, 0.72), 0.35);
            }
            draws.push(DrawCmd {
                mesh_id,
                material_id,
                model: ent.proxy_model(),
                tint,
                snow_weight: 0.0,
                cast_shadow: false,
            });
        }
        draws
    }

    pub fn overlays(&self) -> FlatOverlays {
        let mut overlays = FlatOverlays::default();
        let center = self
            .selected()
            .map(|ent| ent.pos)
            .unwrap_or(self.camera.pos);
        overlays.grid = Some(FlatGrid::new(
            Vec3::new(center.x, self.ground_y_ref, center.z),
            240.0,
        ));
        if let Some(ent) = self.selected() {
            overlays.push_selection(ent.aabb());
            overlays.gizmo = Some(AxisGizmo {
                origin: ent.pos + Vec3::Y * 1.5,
                length_m: 6.0,
            });
        }
        overlays
    }

    pub fn hud_lines(&self) -> Vec<String> {
        let pal = self.place_kind.palette();
        let preset = pal[self.palette_index % pal.len()];
        let mut lines = vec![
            format!(
                "CQ MAP EDITOR  entities={}  {}  snap={}",
                self.entities.len(),
                if self.dirty { "*UNSAVED*" } else { "saved" },
                if self.snap_meters > 0.0 {
                    format!(
                        "{:.1}m/{:.0}deg",
                        self.snap_meters,
                        self.snap_yaw.to_degrees()
                    )
                } else {
                    "OFF".into()
                }
            ),
            format!(
                "place [{}] {}  (1:Bldg 2:GroundH 3:Prop 4:Vehicle 5:Char 6:Hero | X:preset){}",
                self.place_kind.label(),
                preset,
                if self.camera.ortho { "  TOP-DOWN" } else { "" }
            ),
        ];
        if let Some(ent) = self.selected() {
            lines.push(format!(
                "sel: {} [{}] {}  pos=({:.1}, {:.1}, {:.1})  yaw={:.0}deg  size=({:.1}, {:.1}, {:.1})",
                ent.id,
                ent.kind.label(),
                ent.preset,
                ent.pos.x,
                ent.pos.y,
                ent.pos.z,
                ent.yaw.to_degrees(),
                ent.size.x,
                ent.size.y,
                ent.size.z,
            ));
        } else {
            lines.push("sel: none (LMB pick, Tab cycle, P place under crosshair)".into());
        }
        lines.push(format!("status: {}", self.status));
        lines.push(
            "WASD+Space/C fly | Shift fast | Ctrl+WASD/QE move/height | Ctrl+R/F yaw | Ctrl+/- scale/radius | G snap | O ortho | Del delete | Ctrl+Z/Y undo/redo | F5 SAVE meta+.rs | F6 reload | F1 exit"
                .into(),
        );
        lines
    }
}

fn point_to_seg_dist(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let vx = x1 - x0;
    let vy = y1 - y0;
    let len2 = vx * vx + vy * vy;
    if len2 < 1e-4 {
        return ((px - x0) * (px - x0) + (py - y0) * (py - y0)).sqrt();
    }
    let t = (((px - x0) * vx + (py - y0) * vy) / len2).clamp(0.0, 1.0);
    let cx = x0 + t * vx;
    let cy = y0 + t * vy;
    ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt()
}

fn ray_obb(origin: Vec3, dir: Vec3, ent: &CqEntity) -> Option<f32> {
    let (hx, hy, hz) = match ent.kind {
        CqEditKind::Building | CqEditKind::CustomHero => (
            ent.size.x.max(1.0) * 0.5,
            ent.size.y.max(2.0) * 0.5,
            ent.size.z.max(1.0) * 0.5,
        ),
        CqEditKind::GroundHeight => (
            ent.size.x.max(2.0),
            ent.size.y.abs().max(0.8) * 0.5,
            ent.size.x.max(2.0),
        ),
        CqEditKind::Prop => (
            ent.size.x.max(0.8) * 0.5,
            ent.size.y.max(1.0) * 0.5,
            ent.size.z.max(0.8) * 0.5,
        ),
        CqEditKind::VehicleSpawn => (2.2, 0.75, 1.0),
        CqEditKind::CharacterSpawn => (0.4, 0.95, 0.4),
    };
    let center = match ent.kind {
        CqEditKind::GroundHeight => Vec3::new(ent.pos.x, ent.pos.y + ent.size.y * 0.5, ent.pos.z),
        _ => Vec3::new(ent.pos.x, ent.pos.y + hy, ent.pos.z),
    };
    let (sy, cy) = ent.yaw.sin_cos();
    let rx = Vec3::new(cy, 0.0, sy);
    let rz = Vec3::new(-sy, 0.0, cy);
    let rel = origin - center;
    let lo = Vec3::new(rel.dot(rx), rel.y, rel.dot(rz));
    let ld = Vec3::new(dir.dot(rx), dir.y, dir.dot(rz));
    let local_aabb = Aabb::from_center_half(Vec3::ZERO, Vec3::new(hx, hy, hz));
    ray_aabb(lo, ld, local_aabb)
}

fn ray_aabb(origin: Vec3, dir: Vec3, aabb: Aabb) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = 4000.0f32;
    for axis in 0..3 {
        let o = origin[axis];
        let d = dir[axis];
        let lo = aabb.min[axis];
        let hi = aabb.max[axis];
        if d.abs() < 1e-6 {
            if o < lo || o > hi {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t0 = (lo - o) * inv;
            let mut t1 = (hi - o) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

fn render_cq_gen_rs(ov: &CqEditorOverrides) -> String {
    let mut out = String::new();
    out.push_str("//! Auto-generated by the GTCSA Chongqing Map Editor (`--editor-cq`, `F5`).\n");
    out.push_str("//!\n");
    out.push_str("//! Do not hand-edit unless you also update\n");
    out.push_str("//! `assets/maps/chongqing_cbd/cq_editor_overrides.json`.\n");
    out.push_str("#![allow(dead_code)]\n\n");
    out.push_str("#[derive(Clone, Copy, Debug)]\npub struct CqGroundSculpt {\n    pub id: &'static str,\n    pub x: f32,\n    pub z: f32,\n    pub radius_m: f32,\n    pub delta_y: f32,\n}\n\n");
    out.push_str("#[derive(Clone, Copy, Debug)]\npub struct CqPlacedProp {\n    pub id: &'static str,\n    pub preset: &'static str,\n    pub pos: [f32; 3],\n    pub yaw_rad: f32,\n    pub scale: [f32; 3],\n}\n\n");
    out.push_str("#[derive(Clone, Copy, Debug)]\npub struct CqVehicleSpawn {\n    pub id: &'static str,\n    pub vehicle: &'static str,\n    pub pos: [f32; 3],\n    pub yaw_rad: f32,\n}\n\n");
    out.push_str("#[derive(Clone, Copy, Debug)]\npub struct CqCharacterSpawn {\n    pub id: &'static str,\n    pub role: &'static str,\n    pub pos: [f32; 3],\n    pub yaw_rad: f32,\n}\n\n");
    out.push_str("#[derive(Clone, Copy, Debug)]\npub struct CqCustomHero {\n    pub id: &'static str,\n    pub style: &'static str,\n    pub pos: [f32; 3],\n    pub yaw_rad: f32,\n    pub size: [f32; 3],\n}\n\n");

    out.push_str("pub const GROUND_SCULPTS: &[CqGroundSculpt] = &[\n");
    for e in ov
        .entries
        .iter()
        .filter(|e| e.kind == CqEditKind::GroundHeight)
    {
        out.push_str(&format!(
            "    CqGroundSculpt {{ id: {:?}, x: {:.4}, z: {:.4}, radius_m: {:.4}, delta_y: {:.4} }},\n",
            e.id, e.pos[0], e.pos[2], e.size[0], e.size[1]
        ));
    }
    out.push_str("];\n\n");

    out.push_str("pub const PLACED_PROPS: &[CqPlacedProp] = &[\n");
    for e in ov.entries.iter().filter(|e| e.kind == CqEditKind::Prop) {
        out.push_str(&format!(
            "    CqPlacedProp {{ id: {:?}, preset: {:?}, pos: [{:.4}, {:.4}, {:.4}], yaw_rad: {:.4}, scale: [{:.4}, {:.4}, {:.4}] }},\n",
            e.id, e.preset, e.pos[0], e.pos[1], e.pos[2], e.yaw_rad, e.size[0], e.size[1], e.size[2]
        ));
    }
    out.push_str("];\n\n");

    out.push_str("pub const VEHICLE_SPAWNS: &[CqVehicleSpawn] = &[\n");
    for e in ov
        .entries
        .iter()
        .filter(|e| e.kind == CqEditKind::VehicleSpawn)
    {
        out.push_str(&format!(
            "    CqVehicleSpawn {{ id: {:?}, vehicle: {:?}, pos: [{:.4}, {:.4}, {:.4}], yaw_rad: {:.4} }},\n",
            e.id, e.preset, e.pos[0], e.pos[1], e.pos[2], e.yaw_rad
        ));
    }
    out.push_str("];\n\n");

    out.push_str("pub const CHARACTER_SPAWNS: &[CqCharacterSpawn] = &[\n");
    for e in ov
        .entries
        .iter()
        .filter(|e| e.kind == CqEditKind::CharacterSpawn)
    {
        out.push_str(&format!(
            "    CqCharacterSpawn {{ id: {:?}, role: {:?}, pos: [{:.4}, {:.4}, {:.4}], yaw_rad: {:.4} }},\n",
            e.id, e.preset, e.pos[0], e.pos[1], e.pos[2], e.yaw_rad
        ));
    }
    out.push_str("];\n\n");

    out.push_str("pub const CUSTOM_HEROES: &[CqCustomHero] = &[\n");
    for e in ov
        .entries
        .iter()
        .filter(|e| e.kind == CqEditKind::CustomHero)
    {
        out.push_str(&format!(
            "    CqCustomHero {{ id: {:?}, style: {:?}, pos: [{:.4}, {:.4}, {:.4}], yaw_rad: {:.4}, size: [{:.4}, {:.4}, {:.4}] }},\n",
            e.id, e.preset, e.pos[0], e.pos[1], e.pos[2], e.yaw_rad, e.size[0], e.size[1], e.size[2]
        ));
    }
    out.push_str("];\n");
    out
}

fn sync_building_lots(
    lots_path: &Path,
    entities: &BTreeMap<String, CqEntity>,
    deleted: &BTreeSet<String>,
) -> Result<usize, String> {
    let text = std::fs::read_to_string(lots_path)
        .map_err(|e| format!("read {}: {e}", lots_path.display()))?;
    let mut doc: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", lots_path.display()))?;

    let mut touched = 0usize;
    if let Some(chunks) = doc.get_mut("chunks").and_then(|v| v.as_array_mut()) {
        for chunk in chunks {
            let cx = chunk
                .get("cx")
                .and_then(|v| v.as_i64())
                .or_else(|| {
                    chunk
                        .get("coord")
                        .and_then(|c| c.get(0))
                        .and_then(|v| v.as_i64())
                })
                .unwrap_or(0);
            let cz = chunk
                .get("cz")
                .and_then(|v| v.as_i64())
                .or_else(|| {
                    chunk
                        .get("coord")
                        .and_then(|c| c.get(1))
                        .and_then(|v| v.as_i64())
                })
                .unwrap_or(0);
            if let Some(lots) = chunk.get_mut("lots").and_then(|v| v.as_array_mut()) {
                let mut keep = Vec::with_capacity(lots.len());
                for (idx, mut row) in lots.drain(..).enumerate() {
                    let id = format!("cq_lot:{cx}:{cz}:{idx}");
                    if deleted.contains(&id) {
                        touched += 1;
                        continue;
                    }
                    if let Some(ent) = entities.get(&id) {
                        if ent.dirty {
                            row["center"] = serde_json::json!([ent.pos.x, ent.pos.z]);
                            row["yaw_rad"] = serde_json::json!(ent.yaw);
                            row["size"] = serde_json::json!([ent.size.x, ent.size.z]);
                            row["height_m"] = serde_json::json!(ent.size.y);
                            touched += 1;
                        }
                    }
                    keep.push(row);
                }
                *lots = keep;
            }
        }
    }

    if touched > 0 {
        let out = serde_json::to_string_pretty(&doc).map_err(|e| format!("serialize lots: {e}"))?;
        atomic_write(lots_path, &format!("{out}\n"))?;
    }
    Ok(touched)
}
