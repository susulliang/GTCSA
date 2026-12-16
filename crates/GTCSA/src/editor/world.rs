//! Editable world model for the in-game Hammer-style editor (v0.2.4 E).
//!
//! The model is built from the two committed generated documents
//! (`metamap.json`, `building_lots.json`) plus the GTA cohort catalogue. It is
//! deliberately CPU-only and GPU-free so picking, snapping, editing and
//! persistence are ordinary deterministic functions with unit tests.
//!
//! Identity is the W0 contract: a building keeps `lot:<cx>:<cz>:<lot id>` across
//! moves, a roadway is `road:<lane id>`, a parked slot is `car:<slot_id>`, and
//! editor-placed entities keep the ID that was written into the override patch.
//! IDs are never derived from the current position.
//!
//! The compiled documents are the source of truth for everything they contain:
//! a save writes the resolved absolute state into
//! `assets/maps/hk_downtown/editor_overrides.json`, the Python compilers rebuild
//! the documents from their pristine inputs and re-apply that patch, and the
//! editor reloads the baked result. The patch is therefore never re-applied on
//! top of an already baked world (a scale factor would compound); see
//! [`ApplyMode`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use glam::{Mat4, Vec2, Vec3};
use serde_json::Value;

use crate::city_chunks::{BuildingLotsDocument, LotBounds};
use crate::editor::{
    EditOp, EditVerb, EditorOverrides, EntityKind, LayoutTargets, OverrideError, Quantized,
};
use crate::metamap::schema::{CityMetaMap, DistrictId, LaneKindTag, RoadClass};

/// Prefix of a committed building-lot ID (`lot:<cx>:<cz>:<id>`).
pub const LOT_PREFIX: &str = "lot:";
/// Prefix of a committed roadway ID (`road:<lane id>`).
pub const ROAD_PREFIX: &str = "road:";
/// Prefix of a committed parked-slot ID (`car:<slot id>`).
pub const CAR_PREFIX: &str = "car:";
/// Generated city chunk size in metres (`chunk_size_m` in the lot document).
pub const CHUNK_SIZE_M: f32 = 128.0;

/// Default footprint of an archetype when the editor places a new building
/// before the compiler has generated it, `(width, depth, floors, height)`.
///
/// `tools/build_hk_chunks.py::ARCHETYPE_SHAPE` remains authoritative; these are
/// the midpoints of the same ranges, used only for the un-baked preview.
pub fn archetype_default_shape(archetype: &str) -> (f32, f32, u16, f32) {
    match archetype {
        "brutalist_financial_tower" => (26.0, 23.0, 55, 192.0),
        "tong_lau_shophouse" => (15.5, 18.0, 5, 16.0),
        "neon_cyber_arcade" => (21.0, 18.0, 11, 26.0),
        "steel_glass_footbridge" => (33.0, 8.5, 3, 13.0),
        "colonial_bank_colonnade" => (22.0, 19.0, 3, 14.5),
        "glass_curtain_wall_tower" => (25.0, 22.0, 39, 170.0),
        "mid_rise_residential" => (15.0, 17.0, 25, 77.0),
        "elevated_flyover_pylon" => (40.0, 9.5, 1, 8.0),
        "alley_shophouse" => (11.5, 13.0, 4, 13.5),
        "waterfront_warehouse" => (25.0, 20.0, 2, 13.0),
        _ => (16.0, 16.0, 4, 18.0),
    }
}

/// Archetypes the editor can place, in palette order.
pub const BUILDING_PALETTE: [&str; 10] = [
    "tong_lau_shophouse",
    "neon_cyber_arcade",
    "alley_shophouse",
    "colonial_bank_colonnade",
    "mid_rise_residential",
    "brutalist_financial_tower",
    "glass_curtain_wall_tower",
    "steel_glass_footbridge",
    "elevated_flyover_pylon",
    "waterfront_warehouse",
];

/// Parked-car archetypes the editor can place, in palette order.
pub const CAR_PALETTE: [&str; 4] = ["cyber_coupe", "hk_taxi", "delivery_van", "minibus_red"];

/// One editable entity. Fields not relevant to `kind` stay at their defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorEntity {
    /// Stable W0 ID (`lot:…`, `road:…`, `car:…`, or a placed ID).
    pub id: String,
    pub kind: EntityKind,
    pub archetype: Option<String>,
    pub district: Option<DistrictId>,
    pub cohort: Option<String>,
    pub class: Option<RoadClass>,
    /// Absolute centre in metres.
    pub pos: Vec3,
    /// Absolute yaw in radians.
    pub yaw: f32,
    /// Building footprint `(width, depth)` in metres; walkway `(length, width)`.
    pub size: Vec2,
    /// Building height in metres.
    pub height: f32,
    /// Cohort anchor radius in metres.
    pub radius: f32,
    /// Roadway centreline in metres.
    pub points: Vec<Vec3>,
    /// Roadway width in metres (lane `width_m`).
    pub width: f32,
    /// Absolute scale recorded by the last saved patch record (base relative).
    /// The committed documents already contain it, so this is only used to
    /// compose the next scale edit.
    pub scale: Vec3,
    /// True when the committed documents contain this entity.
    pub baked: bool,
}

impl EditorEntity {
    fn new(id: impl Into<String>, kind: EntityKind) -> Self {
        Self {
            id: id.into(),
            kind,
            archetype: None,
            district: None,
            cohort: None,
            class: None,
            pos: Vec3::ZERO,
            yaw: 0.0,
            size: Vec2::ZERO,
            height: 0.0,
            radius: 0.0,
            points: Vec::new(),
            width: 0.0,
            scale: Vec3::ONE,
            baked: false,
        }
    }

    /// Human label for the inspector.
    pub fn label(&self) -> &'static str {
        match self.kind {
            EntityKind::Building => "building",
            EntityKind::Walkway => "walkway",
            EntityKind::Roadway => "roadway",
            EntityKind::ParkedCar => "parked_car",
            EntityKind::CohortAnchor => "cohort_anchor",
        }
    }

    /// Axis-aligned envelope used for picking, selection outlines and the flat
    /// proxy meshes.
    pub fn aabb(&self) -> engine_core::Aabb {
        use engine_core::Aabb;
        match self.kind {
            EntityKind::Building => {
                let (sin, cos) = self.yaw.sin_cos();
                let hx = self.size.x.abs() * 0.5;
                let hz = self.size.y.abs() * 0.5;
                let ex = hx * cos.abs() + hz * sin.abs();
                let ez = hx * sin.abs() + hz * cos.abs();
                let hy = (self.height.max(0.2) * 0.5).max(0.1);
                Aabb::from_center_half(
                    Vec3::new(self.pos.x, self.height.max(0.2) * 0.5, self.pos.z),
                    Vec3::new(ex.max(0.2), hy, ez.max(0.2)),
                )
            }
            EntityKind::Walkway => {
                let (sin, cos) = self.yaw.sin_cos();
                let hx = self.size.x.abs() * 0.5;
                let hz = self.size.y.abs() * 0.5;
                let ex = hx * cos.abs() + hz * sin.abs();
                let ez = hx * sin.abs() + hz * cos.abs();
                Aabb::from_center_half(
                    self.pos + Vec3::Y * 0.06,
                    Vec3::new(ex.max(0.1), 0.12, ez.max(0.1)),
                )
            }
            EntityKind::Roadway => {
                let mut min = Vec3::splat(f32::INFINITY);
                let mut max = Vec3::splat(f32::NEG_INFINITY);
                for point in &self.points {
                    min = min.min(*point);
                    max = max.max(*point);
                }
                if !min.is_finite() || !max.is_finite() {
                    return Aabb::from_center_half(self.pos, Vec3::splat(0.5));
                }
                let pad = (self.width.max(1.0) * 0.5).max(0.3);
                Aabb::from_center_half(
                    (min + max) * 0.5,
                    ((max - min) * 0.5).max(Vec3::splat(pad)) + Vec3::Y * 0.05,
                )
            }
            EntityKind::ParkedCar => {
                Aabb::from_center_half(self.pos + Vec3::Y * 0.75, Vec3::new(2.3, 0.8, 2.3))
            }
            EntityKind::CohortAnchor => Aabb::from_center_half(
                self.pos + Vec3::Y * 0.4,
                Vec3::new(self.radius.max(1.0), 0.4, self.radius.max(1.0)),
            ),
        }
    }

    /// Absolute model matrix of the flat proxy mesh.
    pub fn proxy_model(&self) -> Mat4 {
        match self.kind {
            EntityKind::Building => {
                Mat4::from_translation(Vec3::new(
                    self.pos.x,
                    self.height.max(0.2) * 0.5,
                    self.pos.z,
                )) * Mat4::from_rotation_y(self.yaw)
                    * Mat4::from_scale(Vec3::new(
                        self.size.x.max(0.2),
                        self.height.max(0.2),
                        self.size.y.max(0.2),
                    ))
            }
            EntityKind::Walkway => {
                Mat4::from_translation(self.pos + Vec3::Y * 0.06)
                    * Mat4::from_rotation_y(self.yaw)
                    * Mat4::from_scale(Vec3::new(self.size.x.max(0.2), 0.12, self.size.y.max(0.2)))
            }
            EntityKind::CohortAnchor => {
                Mat4::from_translation(self.pos + Vec3::Y * 0.03)
                    * Mat4::from_scale(Vec3::new(self.radius.max(1.0), 0.06, self.radius.max(1.0)))
            }
            _ => {
                Mat4::from_translation(self.pos + Vec3::Y * 0.75)
                    * Mat4::from_rotation_y(self.yaw)
                    * Mat4::from_scale(Vec3::new(4.4, 1.4, 1.9))
            }
        }
    }

    /// Full resolved `place` record for this entity. Saving always writes the
    /// final absolute state, one record per ID.
    pub fn to_place_op(&self) -> EditOp {
        let mut op = EditOp::delete(self.id.clone(), self.kind);
        op.op = EditVerb::Place;
        op.pos = Some(vec3q(self.pos));
        op.yaw_rad = Some(q(self.yaw));
        match self.kind {
            EntityKind::Building => {
                op.archetype = self.archetype.clone();
                op.district = self.district;
                op.scale = Some(vec3q(self.scale));
            }
            EntityKind::Walkway => {
                op.length_m = Some(q(self.size.x));
                op.width_m = Some(q(self.size.y));
            }
            EntityKind::Roadway => {
                op.class = self.class;
                op.points = Some(self.points.iter().copied().map(vec3q).collect());
            }
            EntityKind::ParkedCar => op.archetype = self.archetype.clone(),
            EntityKind::CohortAnchor => {
                op.cohort = self.cohort.clone();
                op.radius_m = Some(q(self.radius));
            }
        }
        op
    }
}

fn q(value: f32) -> Quantized {
    Quantized::new(value as f64)
}

fn vec3q(value: Vec3) -> [Quantized; 3] {
    [q(value.x), q(value.y), q(value.z)]
}

fn vec3_from_quantized(value: [Quantized; 3]) -> Vec3 {
    Vec3::new(value[0].as_f32(), value[1].as_f32(), value[2].as_f32())
}

/// How a patch is interpreted when it is applied to a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyMode {
    /// Editor load: the documents are the truth, so only tombstones and
    /// entities that are not baked yet (plus the patch-only walkway/cohort
    /// markers) are materialised. This is the "never reapply a patch to an
    /// already baked world" rule.
    TrustBaked,
    /// Compiler preview: apply every absolute operation to the pristine base
    /// world. Mirrors `tools/hk_editor_overrides.py` and is what the tests use.
    RebuildBase,
}

/// What a patch did to the world, for the editor HUD.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub placed: usize,
    pub moved: usize,
    pub rotated: usize,
    pub scaled: usize,
    pub deleted: usize,
    pub skipped_baked: usize,
}

impl ApplyReport {
    /// One-line summary.
    pub fn summary(&self) -> String {
        format!(
            "placed={} moved={} rotated={} scaled={} deleted={} (baked, not reapplied={})",
            self.placed, self.moved, self.rotated, self.scaled, self.deleted, self.skipped_baked
        )
    }
}

/// A GTA cohort anchor exposed to the editor (`gang_cohort_specs`).
#[derive(Clone, Debug, PartialEq)]
pub struct CohortAnchorSource {
    pub id: String,
    pub cohort: String,
    pub pos: Vec3,
    pub yaw: f32,
    pub radius: f32,
}

/// The editable world.
pub struct EditorWorld {
    /// Compiled layout revision (digest of the two committed documents).
    pub revision: String,
    /// City envelope from the lot document.
    pub bounds: LotBounds,
    entities: BTreeMap<String, EditorEntity>,
    /// IDs removed by a tombstone in the loaded patch.
    pub tombstones: BTreeSet<String>,
}

impl EditorWorld {
    /// Loads the committed documents and the cohort catalogue.
    pub fn load(
        metamap_text: &str,
        lots_text: &str,
        cohorts: &[CohortAnchorSource],
    ) -> Result<Self, String> {
        let metamap_value: Value =
            serde_json::from_str(metamap_text).map_err(|err| format!("metamap.json: {err}"))?;
        let lots_value: Value =
            serde_json::from_str(lots_text).map_err(|err| format!("building_lots.json: {err}"))?;
        let metamap: CityMetaMap = serde_json::from_value(metamap_value.clone())
            .map_err(|err| format!("metamap: {err}"))?;
        let lots: BuildingLotsDocument = serde_json::from_value(lots_value.clone())
            .map_err(|err| format!("building_lots: {err}"))?;
        let revision = layout_revision(&metamap_value, Some(&lots_value));
        let bounds = lots.city_bounds.clone();

        let node_pos: BTreeMap<u32, Vec3> = metamap
            .nodes
            .iter()
            .map(|node| (node.id, node.position()))
            .collect();

        let mut entities = BTreeMap::new();

        // Buildings: generated lots only (the authored hero geometry has none).
        for chunk in lots.generated_chunks() {
            for lot in &chunk.lots {
                let id = lot
                    .lot_id
                    .clone()
                    .unwrap_or_else(|| format!("{LOT_PREFIX}{}:{}:{}", chunk.cx, chunk.cz, lot.id));
                let mut entity = EditorEntity::new(id, EntityKind::Building);
                entity.archetype = Some(lot.archetype.clone());
                entity.district = DistrictId::from_wire(&chunk.district);
                entity.pos = Vec3::new(lot.center[0], 0.0, lot.center[1]);
                entity.yaw = lot.yaw_rad;
                entity.size = Vec2::from(lot.size);
                entity.height = lot.height_m;
                entity.baked = true;
                entities.insert(entity.id.clone(), entity);
            }
        }

        // Roadways: every driving lane that is not a junction connector.
        for lane in &metamap.lanes {
            if lane.lane_kind == LaneKindTag::Junction {
                continue;
            }
            let mut points: Vec<Vec3> = lane
                .control_points
                .iter()
                .copied()
                .map(Vec3::from)
                .collect();
            if points.len() < 2 {
                points.clear();
                if let Some(from) = node_pos.get(&lane.from_node) {
                    points.push(*from);
                }
                if let Some(to) = node_pos.get(&lane.to_node) {
                    points.push(*to);
                }
            }
            if points.len() < 2 {
                continue;
            }
            let mut entity =
                EditorEntity::new(format!("{ROAD_PREFIX}{}", lane.id), EntityKind::Roadway);
            entity.class = Some(lane.class);
            entity.district = Some(lane.district);
            entity.width = lane.width_m;
            entity.pos = polyline_center(&points);
            entity.yaw = polyline_yaw(&points);
            entity.points = points;
            entity.baked = true;
            entities.insert(entity.id.clone(), entity);
        }

        // Parked slots: stable `slot_id` written by the metamap compiler.
        for (index, slot) in metamap.parked_vehicles.iter().enumerate() {
            let slot_id = slot
                .slot_id
                .clone()
                .unwrap_or_else(|| format!("{index:04}"));
            let mut entity =
                EditorEntity::new(format!("{CAR_PREFIX}{slot_id}"), EntityKind::ParkedCar);
            entity.archetype = slot.allowed_archetypes.first().cloned();
            entity.pos = slot.position();
            entity.yaw = slot.yaw_rad;
            entity.baked = true;
            entities.insert(entity.id.clone(), entity);
        }

        // GTA cohort anchors come from the gameplay catalogue, not the map JSON.
        for cohort in cohorts {
            let mut entity =
                EditorEntity::new(format!("coh:{}", cohort.id), EntityKind::CohortAnchor);
            entity.cohort = Some(cohort.cohort.clone());
            entity.pos = cohort.pos;
            entity.yaw = cohort.yaw;
            entity.radius = cohort.radius;
            entity.baked = false;
            entities.insert(entity.id.clone(), entity);
        }

        // Editor-placed roadways that the compiler has emitted.
        if let Some(roads) = metamap_value.get("editor_roads").and_then(Value::as_array) {
            for row in roads {
                if let Some(entity) = roadway_from_json(row) {
                    entities.insert(entity.id.clone(), entity);
                }
            }
        }

        Ok(Self {
            revision,
            bounds,
            entities,
            tombstones: BTreeSet::new(),
        })
    }

    /// Reads and loads the committed documents.
    pub fn load_from_paths(
        metamap_path: &Path,
        lots_path: &Path,
        cohorts: &[CohortAnchorSource],
    ) -> Result<Self, String> {
        let metamap = std::fs::read_to_string(metamap_path)
            .map_err(|err| format!("{} is unreadable: {err}", metamap_path.display()))?;
        let lots = std::fs::read_to_string(lots_path)
            .map_err(|err| format!("{} is unreadable: {err}", lots_path.display()))?;
        Self::load(&metamap, &lots, cohorts)
    }

    /// Every entity, ID-sorted.
    pub fn entities(&self) -> impl Iterator<Item = &EditorEntity> {
        self.entities.values()
    }

    /// Entity snapshot for the bounded undo ring.
    pub fn entities_snapshot(&self) -> BTreeMap<String, EditorEntity> {
        self.entities.clone()
    }

    /// Restores an undo snapshot.
    pub fn restore(
        &mut self,
        entities: BTreeMap<String, EditorEntity>,
        tombstones: BTreeSet<String>,
    ) {
        self.entities = entities;
        self.tombstones = tombstones;
    }

    /// Entity by ID.
    pub fn entity(&self, id: &str) -> Option<&EditorEntity> {
        self.entities.get(id)
    }

    /// Mutable entity by ID.
    pub fn entity_mut(&mut self, id: &str) -> Option<&mut EditorEntity> {
        self.entities.get_mut(id)
    }

    /// Inserts or replaces an entity.
    pub fn insert(&mut self, entity: EditorEntity) {
        self.tombstones.remove(&entity.id);
        self.entities.insert(entity.id.clone(), entity);
    }

    /// Removes an entity and records a tombstone.
    pub fn remove(&mut self, id: &str) -> Option<EditorEntity> {
        let removed = self.entities.remove(id);
        if removed.is_some() {
            self.tombstones.insert(id.to_string());
        }
        removed
    }

    /// Target index for schema validation (revision + every live ID).
    pub fn targets(&self) -> LayoutTargets {
        LayoutTargets::new(
            self.revision.clone(),
            self.entities
                .keys()
                .cloned()
                .chain(self.tombstones.iter().cloned()),
        )
    }

    /// Applies a validated patch. See [`ApplyMode`].
    pub fn apply(
        &mut self,
        patch: &EditorOverrides,
        mode: ApplyMode,
    ) -> Result<ApplyReport, Vec<OverrideError>> {
        patch.validate(&self.targets())?;
        let mut report = ApplyReport::default();
        for op in &patch.ops {
            match op.op {
                EditVerb::Delete => {
                    if self.entities.remove(&op.id).is_some() {
                        report.deleted += 1;
                    }
                    self.tombstones.insert(op.id.clone());
                }
                EditVerb::Place => {
                    let prior = self.entities.get(&op.id).cloned();
                    let baked = prior.as_ref().is_some_and(|entity| entity.baked);
                    if baked && mode == ApplyMode::TrustBaked {
                        // The compiled document already contains this record.
                        report.skipped_baked += 1;
                        verify_baked_place(&mut self.entities, op);
                        continue;
                    }
                    let entity = entity_from_op(op, prior.as_ref());
                    self.entities.insert(entity.id.clone(), entity);
                    report.placed += 1;
                }
                EditVerb::Move | EditVerb::Rotate | EditVerb::Scale => {
                    let baked = self.entities.get(&op.id).is_some_and(|e| e.baked);
                    if baked && mode == ApplyMode::TrustBaked {
                        report.skipped_baked += 1;
                        continue;
                    }
                    let Some(entity) = self.entities.get_mut(&op.id) else {
                        continue;
                    };
                    match op.op {
                        EditVerb::Move => {
                            if entity.kind == EntityKind::Roadway {
                                if let Some(points) = &op.points {
                                    entity.points =
                                        points.iter().copied().map(vec3_from_quantized).collect();
                                }
                            } else if let Some(pos) = op.pos {
                                entity.pos = vec3_from_quantized(pos);
                            }
                            report.moved += 1;
                        }
                        EditVerb::Rotate => {
                            if let Some(yaw) = op.yaw_rad {
                                entity.yaw = yaw.as_f32();
                            }
                            report.rotated += 1;
                        }
                        EditVerb::Scale => {
                            if let Some(scale) = op.scale {
                                apply_scale(entity, Vec3::from(scale.map(Quantized::as_f32)));
                            }
                            report.scaled += 1;
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        Ok(report)
    }

    /// Ray pick against every entity envelope. Returns the nearest hit ID.
    pub fn pick(&self, origin: Vec3, direction: Vec3) -> Option<(String, f32)> {
        let mut best: Option<(String, f32)> = None;
        for entity in self.entities.values() {
            let aabb = entity.aabb();
            if let Some(t) = ray_aabb(origin, direction, aabb.min, aabb.max) {
                if best.as_ref().is_none_or(|(_, best_t)| t < *best_t) {
                    best = Some((entity.id.clone(), t));
                }
            }
        }
        best
    }

    /// Distance from `point` to the nearest building footprint edge, used for
    /// the default camera framing.
    pub fn building_count(&self) -> usize {
        self.entities
            .values()
            .filter(|e| e.kind == EntityKind::Building)
            .count()
    }
}

/// Mirrors `tools/hk_editor_overrides.py::layout_revision`.
///
/// Canonical text uses sorted keys, `(',', ':')` separators and UTF-8 strings,
/// exactly like Python's `json.dumps(sort_keys=True, separators=(",", ":"),
/// ensure_ascii=False)`. Generated documents never contain exponent-formatted
/// numbers, so `serde_json`'s shortest round-trip formatting matches Python's
/// `repr` on every value the compilers emit.
pub fn layout_revision(metamap: &Value, lots: Option<&Value>) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"gtcsa-layout-v1\n");
    bytes.extend_from_slice(canonical_json(metamap).as_bytes());
    bytes.push(b'\n');
    match lots {
        Some(lots) => bytes.extend_from_slice(canonical_json(lots).as_bytes()),
        None => bytes.extend_from_slice(b"<absent>"),
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let hex: String = digest
        .as_ref()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("layout-{hex}")
}

/// Canonical JSON text (`sort_keys`, no whitespace, UTF-8).
pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(value).expect("serde_json::Value always serializes")
}

/// Slab ray/AABB intersection returning the entry distance.
pub fn ray_aabb(origin: Vec3, direction: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let mut t_min = f32::NEG_INFINITY;
    let mut t_max = f32::INFINITY;
    for axis in 0..3 {
        let o = origin[axis];
        let d = direction[axis];
        if d.abs() < 1e-6 {
            if o < min[axis] || o > max[axis] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / d;
        let mut t1 = (min[axis] - o) * inv;
        let mut t2 = (max[axis] - o) * inv;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        t_min = t_min.max(t1);
        t_max = t_max.min(t2);
        if t_min > t_max {
            return None;
        }
    }
    if t_max < 0.0 {
        None
    } else {
        Some(t_min.max(0.0))
    }
}

/// Snaps `value` to the nearest multiple of `step` (`step <= 0` disables).
pub fn snap_scalar(value: f32, step: f32) -> f32 {
    if step <= 0.0 {
        return value;
    }
    let snapped = (value / step).round() * step;
    if snapped == 0.0 { 0.0 } else { snapped }
}

/// Snaps every component of `value`.
pub fn snap_vec3(value: Vec3, step: f32) -> Vec3 {
    Vec3::new(
        snap_scalar(value.x, step),
        snap_scalar(value.y, step),
        snap_scalar(value.z, step),
    )
}

/// Yaw in the `-Z` forward convention used by the player and vehicles.
pub fn yaw_from_direction(direction: Vec3) -> f32 {
    (-direction.x).atan2(-direction.z)
}

fn polyline_center(points: &[Vec3]) -> Vec3 {
    if points.is_empty() {
        return Vec3::ZERO;
    }
    points.iter().copied().sum::<Vec3>() / points.len() as f32
}

fn polyline_yaw(points: &[Vec3]) -> f32 {
    let Some(first) = points.first() else {
        return 0.0;
    };
    let Some(last) = points.last() else {
        return 0.0;
    };
    yaw_from_direction(*last - *first)
}

fn apply_scale(entity: &mut EditorEntity, scale: Vec3) {
    // `scale` is absolute relative to the pristine archetype massing, so the
    // live size is the current size times the relative change. The caller
    // composes patch multipliers; the world only tracks the absolute factor.
    let previous = entity.scale;
    let ratio = Vec3::new(
        if previous.x.abs() > 1e-6 {
            scale.x / previous.x
        } else {
            scale.x
        },
        if previous.y.abs() > 1e-6 {
            scale.y / previous.y
        } else {
            scale.y
        },
        if previous.z.abs() > 1e-6 {
            scale.z / previous.z
        } else {
            scale.z
        },
    );
    entity.scale = scale;
    match entity.kind {
        EntityKind::Building => {
            entity.size.x = (entity.size.x * ratio.x).max(0.2);
            entity.size.y = (entity.size.y * ratio.z).max(0.2);
            entity.height = (entity.height * ratio.y).max(0.2);
        }
        EntityKind::Walkway => {
            entity.size.x = (entity.size.x * ratio.x).max(0.2);
            entity.size.y = (entity.size.y * ratio.z).max(0.05);
        }
        EntityKind::Roadway => {
            let center = polyline_center(&entity.points);
            for point in &mut entity.points {
                *point = center + (*point - center) * Vec3::new(ratio.x, 1.0, ratio.z);
            }
        }
        _ => {}
    }
}

fn verify_baked_place(entities: &mut BTreeMap<String, EditorEntity>, op: &EditOp) {
    // The compiled document wins. The patch record is still used to remember
    // the base-relative scale so the next scale edit composes correctly.
    if let Some(entity) = entities.get_mut(&op.id) {
        if let Some(scale) = op.scale {
            entity.scale = Vec3::from(scale.map(Quantized::as_f32));
        }
    }
}

fn entity_from_op(op: &EditOp, prior: Option<&EditorEntity>) -> EditorEntity {
    let mut entity = EditorEntity::new(op.id.clone(), op.kind);
    entity.archetype = op.archetype.clone();
    entity.district = op.district;
    entity.cohort = op.cohort.clone();
    entity.class = op.class;
    entity.baked = false;
    entity.pos = op
        .pos
        .map(|pos| Vec3::from(pos.map(Quantized::as_f32)))
        .unwrap_or(Vec3::ZERO);
    entity.yaw = op.yaw_rad.map(Quantized::as_f32).unwrap_or(0.0);
    entity.scale = op
        .scale
        .map(|scale| Vec3::from(scale.map(Quantized::as_f32)))
        .unwrap_or(Vec3::ONE);
    match op.kind {
        EntityKind::Building => {
            let (base_width, base_depth, base_height) = match prior {
                Some(prior) => (
                    prior.size.x / prior.scale.x.max(1e-6),
                    prior.size.y / prior.scale.z.max(1e-6),
                    prior.height / prior.scale.y.max(1e-6),
                ),
                None => {
                    let (width, depth, _floors, height) =
                        archetype_default_shape(op.archetype.as_deref().unwrap_or_default());
                    (width, depth, height)
                }
            };
            entity.size = Vec2::new(base_width * entity.scale.x, base_depth * entity.scale.z);
            entity.height = base_height * entity.scale.y;
        }
        EntityKind::Walkway => {
            // Walkway length/width are absolute metres, not a multiplier.
            entity.size = Vec2::new(
                op.length_m.map(Quantized::as_f32).unwrap_or(12.0),
                op.width_m.map(Quantized::as_f32).unwrap_or(2.4),
            );
            entity.scale = Vec3::ONE;
        }
        EntityKind::Roadway => {
            entity.width = prior.map_or(4.0, |prior| prior.width);
            entity.points = op
                .points
                .as_ref()
                .map(|points| points.iter().copied().map(vec3_from_quantized).collect())
                .unwrap_or_default();
            entity.pos = polyline_center(&entity.points);
            entity.yaw = polyline_yaw(&entity.points);
        }
        EntityKind::ParkedCar => {}
        EntityKind::CohortAnchor => {
            entity.radius = op.radius_m.map(Quantized::as_f32).unwrap_or(12.0);
        }
    }
    entity
}

fn roadway_from_json(row: &Value) -> Option<EditorEntity> {
    let id = row.get("id")?.as_str()?.to_string();
    let class = row
        .get("class")
        .and_then(Value::as_str)
        .and_then(RoadClass::from_wire)?;
    let points: Vec<Vec3> = row
        .get("points")?
        .as_array()?
        .iter()
        .filter_map(|point| {
            let values = point.as_array()?;
            Some(Vec3::new(
                values.first()?.as_f64()? as f32,
                values.get(1)?.as_f64()? as f32,
                values.get(2)?.as_f64()? as f32,
            ))
        })
        .collect();
    if points.len() < 2 {
        return None;
    }
    let mut entity = EditorEntity::new(id, EntityKind::Roadway);
    entity.class = Some(class);
    entity.width = 4.0;
    entity.pos = polyline_center(&points);
    entity.yaw = polyline_yaw(&points);
    entity.points = points;
    entity.baked = true;
    Some(entity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{EditOp, EditVerb, EditorOverrides};

    fn map_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/maps/hk_downtown")
    }

    fn load_world() -> EditorWorld {
        EditorWorld::load_from_paths(
            &map_dir().join("metamap.json"),
            &map_dir().join("building_lots.json"),
            &[],
        )
        .expect("committed documents load")
    }

    fn move_op(id: &str, kind: EntityKind, pos: Vec3) -> EditOp {
        let mut op = EditOp::delete(id, kind);
        op.op = EditVerb::Move;
        op.pos = Some(vec3q(pos));
        op
    }

    #[test]
    fn committed_documents_parse_and_index_stable_ids() {
        let world = load_world();
        assert!(world.building_count() > 100, "generated lots are indexed");
        let buildings: Vec<_> = world
            .entities()
            .filter(|entity| entity.kind == EntityKind::Building)
            .collect();
        assert!(!buildings.is_empty());
        for building in &buildings {
            assert!(
                building.id.starts_with(LOT_PREFIX),
                "building identity is a lot ID: {}",
                building.id
            );
        }
        let roads = world
            .entities()
            .filter(|entity| entity.kind == EntityKind::Roadway)
            .count();
        assert!(roads > 50, "driving lanes are selectable, got {roads}");
        assert!(world.revision.starts_with("layout-"));
        assert_eq!(world.revision.len(), "layout-".len() + 16);
    }

    #[test]
    fn layout_revision_matches_the_python_contract() {
        // Cross-language golden: tools/tests/test_validators.py asserts the same
        // constant, so a canonical-JSON or float-format drift fails both.
        let metamap: Value =
            serde_json::from_str(&std::fs::read_to_string(map_dir().join("metamap.json")).unwrap())
                .unwrap();
        let lots: Value = serde_json::from_str(
            &std::fs::read_to_string(map_dir().join("building_lots.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            layout_revision(&metamap, Some(&lots)),
            "layout-d09a03c43854901e"
        );
    }

    #[test]
    fn committed_patch_is_canonical_and_already_baked() {
        let path = map_dir().join("editor_overrides.json");
        let text = std::fs::read_to_string(&path).expect("committed patch exists");
        let document = EditorOverrides::parse(&text).expect("committed patch is schema v1");
        assert_eq!(
            document.to_canonical_json(),
            text,
            "committed patch is written in canonical form"
        );
        let world = load_world();
        document
            .validate(&world.targets())
            .expect("committed patch matches the compiled revision and IDs");
        for op in &document.ops {
            if op.op == EditVerb::Move {
                let entity = world.entity(&op.id).expect("patch target still exists");
                let pos = op.pos.expect("move carries an absolute position");
                assert!((entity.pos.x - pos[0].as_f32()).abs() < 1e-3);
                assert!((entity.pos.z - pos[2].as_f32()).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn ray_pick_selects_the_surface_in_front() {
        let world = load_world();
        let building = world
            .entities()
            .find(|entity| entity.kind == EntityKind::Building)
            .expect("a generated building")
            .clone();
        let aabb = building.aabb();
        let center = (aabb.min + aabb.max) * 0.5;
        let origin = Vec3::new(aabb.max.x + 2.0, center.y, center.z);
        let (id, distance) = world
            .pick(origin, Vec3::NEG_X)
            .expect("ray hits the building");
        assert_eq!(id, building.id);
        assert!(distance < 2.5, "picks the near face, got {distance}");
    }

    #[test]
    fn move_edits_apply_to_the_base_world() {
        let mut world = load_world();
        let building = world
            .entities()
            .find(|entity| entity.kind == EntityKind::Building)
            .cloned()
            .unwrap();
        let target = building.pos + Vec3::new(2.5, 0.0, -1.5);
        let mut patch = EditorOverrides::new(world.revision.clone());
        patch
            .ops
            .push(move_op(&building.id, EntityKind::Building, target));
        let report = world
            .apply(&patch, ApplyMode::RebuildBase)
            .expect("valid patch applies");
        assert_eq!(report.moved, 1);
        let moved = world.entity(&building.id).unwrap();
        assert!((moved.pos.x - target.x).abs() < 1e-4);
        assert!((moved.pos.z - target.z).abs() < 1e-4);
    }

    #[test]
    fn baked_entities_are_not_reapplied_in_trust_mode() {
        let mut world = load_world();
        let building = world
            .entities()
            .find(|entity| entity.kind == EntityKind::Building)
            .cloned()
            .unwrap();
        let mut patch = EditorOverrides::new(world.revision.clone());
        patch.ops.push(move_op(
            &building.id,
            EntityKind::Building,
            building.pos + Vec3::X * 10.0,
        ));
        let report = world
            .apply(&patch, ApplyMode::TrustBaked)
            .expect("valid patch loads");
        assert_eq!(report.skipped_baked, 1);
        assert_eq!(world.entity(&building.id).unwrap().pos, building.pos);
    }

    #[test]
    fn tombstones_remove_the_entity_and_survive_as_records() {
        let mut world = load_world();
        let building = world
            .entities()
            .find(|entity| entity.kind == EntityKind::Building)
            .cloned()
            .unwrap();
        let mut patch = EditorOverrides::new(world.revision.clone());
        patch
            .ops
            .push(EditOp::delete(&building.id, EntityKind::Building));
        let report = world
            .apply(&patch, ApplyMode::RebuildBase)
            .expect("tombstone applies");
        assert_eq!(report.deleted, 1);
        assert!(world.entity(&building.id).is_none());
        assert!(world.tombstones.contains(&building.id));
        // A second load with the same tombstone is a no-op, not an error.
        let mut again = load_world();
        let report = again
            .apply(&patch, ApplyMode::RebuildBase)
            .expect("idempotent tombstone");
        assert_eq!(report.deleted, 1);
        assert!(again.entity(&building.id).is_none());
    }

    #[test]
    fn stale_layout_revisions_are_rejected_without_touching_the_world() {
        let mut world = load_world();
        let building = world
            .entities()
            .find(|entity| entity.kind == EntityKind::Building)
            .cloned()
            .unwrap();
        let mut patch = EditorOverrides::new("layout-0000000000000000");
        patch.ops.push(move_op(
            &building.id,
            EntityKind::Building,
            building.pos + Vec3::X,
        ));
        let errors = world.apply(&patch, ApplyMode::RebuildBase).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|error| matches!(error, OverrideError::BaseRevisionMismatch { .. }))
        );
        assert_eq!(world.entity(&building.id).unwrap().pos, building.pos);
    }

    #[test]
    fn scale_is_absolute_against_the_pristine_massing() {
        let mut world = load_world();
        let building = world
            .entities()
            .find(|entity| entity.kind == EntityKind::Building)
            .cloned()
            .unwrap();
        let mut op = EditOp::delete(&building.id, EntityKind::Building);
        op.op = EditVerb::Scale;
        op.scale = Some([q(2.0), q(1.0), q(2.0)]);
        let mut patch = EditorOverrides::new(world.revision.clone());
        patch.ops.push(op);
        world.apply(&patch, ApplyMode::RebuildBase).unwrap();
        let scaled = world.entity(&building.id).unwrap();
        assert!((scaled.size.x - building.size.x * 2.0).abs() < 1e-3);
        assert!((scaled.size.y - building.size.y * 2.0).abs() < 1e-3);
        assert!((scaled.height - building.height).abs() < 1e-3);
    }

    #[test]
    fn cohort_catalogue_anchors_are_editable_entities() {
        let cohorts = [CohortAnchorSource {
            id: "anchor_test".into(),
            cohort: "neon_dragons".into(),
            pos: Vec3::new(4.0, 0.0, -12.0),
            yaw: 0.5,
            radius: 9.0,
        }];
        let world = EditorWorld::load_from_paths(
            &map_dir().join("metamap.json"),
            &map_dir().join("building_lots.json"),
            &cohorts,
        )
        .unwrap();
        let anchor = world.entity("coh:anchor_test").expect("anchor indexed");
        assert_eq!(anchor.kind, EntityKind::CohortAnchor);
        assert!(!anchor.baked);
    }

    #[test]
    fn snap_quantizes_positions_and_yaw() {
        assert!((snap_scalar(1.24, 0.5) - 1.0).abs() < 1e-6);
        assert!((snap_scalar(1.26, 0.5) - 1.5).abs() < 1e-6);
        assert_eq!(snap_scalar(-0.1, 0.5), 0.0);
        let snapped = snap_vec3(Vec3::new(-0.26, 0.74, 3.99), 0.5);
        assert_eq!(snapped, Vec3::new(-0.5, 0.5, 4.0));
        let yaw = snap_scalar(0.30, std::f32::consts::PI / 12.0);
        assert!((yaw - std::f32::consts::PI / 12.0).abs() < 1e-6);
    }

    #[test]
    fn canonical_json_matches_python_key_order_and_compact_separators() {
        let value: Value =
            serde_json::from_str(r#"{"b":1.5,"a":[3,{"d":2.25,"c":-0.0}]}"#).unwrap();
        assert_eq!(
            canonical_json(&value),
            r#"{"a":[3,{"c":-0.0,"d":2.25}],"b":1.5}"#
        );
    }
}
