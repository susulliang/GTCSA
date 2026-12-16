//! GPU-free editor runtime: free-fly camera, picking, snapping, operations,
//! undo/redo, persistence and the auto-regeneration hand-off (v0.2.4 E).
//!
//! `main.rs` owns the winit input mapping and the single renderer call; this
//! module owns every decision so the behaviour is unit-testable without a GPU.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use glam::{Mat4, Vec3, Vec4};

use crate::editor::regen::{self, RegenReport};
use crate::editor::world::{
    CohortAnchorSource, EditorEntity, EditorWorld, archetype_default_shape, snap_scalar, snap_vec3,
};
use crate::editor::{EditOp, EditorOverrides, EntityKind, GENERATED_BY, SCHEMA_VERSION};
use crate::metamap::schema::{DistrictId, RoadClass};
use engine_core::Aabb;
use engine_render::{AxisGizmo, DrawCmd, FlatGrid, FlatOverlays};

/// Grid snap in metres.
pub const SNAP_METERS: f32 = 0.5;
/// Yaw snap in radians (15°).
pub const SNAP_YAW: f32 = std::f32::consts::PI / 12.0;
/// Bounded undo depth.
pub const UNDO_DEPTH: usize = 32;
/// Default fly speed in metres per second.
pub const FLY_SPEED: f32 = 22.0;

/// Files the editor reads and writes.
#[derive(Clone, Debug)]
pub struct EditorPaths {
    /// `assets/maps/hk_downtown/editor_overrides.json` (or `--editor-output`).
    pub patch: PathBuf,
    pub metamap: PathBuf,
    pub lots: PathBuf,
}

impl EditorPaths {
    /// Resolves the three documents through [`crate::runtime_paths`].
    pub fn resolve(patch: Option<PathBuf>) -> Self {
        let metamap = crate::runtime_paths::asset_path("assets/maps/hk_downtown/metamap.json");
        let lots = crate::runtime_paths::asset_path("assets/maps/hk_downtown/building_lots.json");
        let patch = patch.unwrap_or_else(|| {
            crate::runtime_paths::asset_path("assets/maps/hk_downtown/editor_overrides.json")
        });
        Self {
            patch,
            metamap,
            lots,
        }
    }
}

/// Free-fly / top-down camera.
#[derive(Clone, Copy, Debug)]
pub struct FreeCamera {
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Top-down orthographic preview.
    pub ortho: bool,
    /// Orthographic half-height in metres.
    pub ortho_height: f32,
    /// Fly speed in metres per second.
    pub speed: f32,
}

impl Default for FreeCamera {
    fn default() -> Self {
        Self {
            pos: Vec3::new(16.0, 30.0, 46.0),
            yaw: 0.05,
            pitch: -0.42,
            ortho: false,
            ortho_height: 60.0,
            speed: FLY_SPEED,
        }
    }
}

impl FreeCamera {
    /// Unit forward vector (the player convention: yaw 0 looks down `-Z`).
    pub fn forward(&self) -> Vec3 {
        Vec3::new(
            -self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            -self.yaw.cos() * self.pitch.cos(),
        )
        .normalize()
    }

    /// Horizontal right vector.
    pub fn right(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin())
    }

    /// Applies mouse look in radians.
    pub fn look(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.0024;
        self.pitch = (self.pitch - dy * 0.0024).clamp(-1.52, 1.52);
    }

    /// Moves along the camera basis. `forward`/`right`/`up` are in `-1..1`.
    pub fn fly(&mut self, forward: f32, right: f32, up: f32, dt: f32, fast: bool) {
        let speed = self.speed * if fast { 3.0 } else { 1.0 };
        let basis_forward = if self.ortho {
            let flat = Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos());
            flat
        } else {
            self.forward()
        };
        self.pos += (basis_forward * forward + self.right() * right + Vec3::Y * up) * speed * dt;
    }

    /// View and projection matrices for the current size.
    pub fn view_proj(&self, aspect: f32) -> (Mat4, Mat4) {
        if self.ortho {
            let eye = self.pos + Vec3::Y * self.ortho_height;
            let up = Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos());
            let view = glam::camera::rh::view::look_at_mat4(eye, self.pos, up);
            let half_h = self.ortho_height.max(1.0);
            let proj = glam::camera::rh::proj::directx::orthographic(
                -half_h * aspect,
                half_h * aspect,
                -half_h,
                half_h,
                0.05,
                4000.0,
            );
            (view, proj)
        } else {
            let view =
                glam::camera::rh::view::look_at_mat4(self.pos, self.pos + self.forward(), Vec3::Y);
            let proj = glam::camera::rh::proj::directx::perspective(
                70.0f32.to_radians(),
                aspect.max(0.01),
                0.08,
                4000.0,
            );
            (view, proj)
        }
    }

    /// Screen-centre picking ray (`ndc = 0,0`).
    pub fn center_ray(&self, aspect: f32) -> (Vec3, Vec3) {
        let (view, proj) = self.view_proj(aspect);
        let inv = (proj * view).inverse();
        let unproject = |z: f32| {
            let point = inv * Vec4::new(0.0, 0.0, z, 1.0);
            point.truncate() / point.w
        };
        let near = unproject(0.0);
        let far = unproject(1.0);
        (near, (far - near).normalize_or_zero())
    }

    /// Intersection of the centre ray with the `y = plane_y` ground plane.
    pub fn ground_point(&self, aspect: f32, plane_y: f32) -> Option<Vec3> {
        let (origin, direction) = self.center_ray(aspect);
        if direction.y.abs() < 1e-5 {
            return None;
        }
        let t = (plane_y - origin.y) / direction.y;
        if t < 0.0 {
            return None;
        }
        Some(origin + direction * t)
    }
}

#[derive(Clone)]
struct Snapshot {
    entities: BTreeMap<String, EditorEntity>,
    tombstones: BTreeSet<String>,
    edited: BTreeSet<String>,
    base_ops: Vec<EditOp>,
    selection: Option<String>,
}

/// The editor session.
pub struct EditorRuntime {
    pub world: EditorWorld,
    pub paths: EditorPaths,
    pub camera: FreeCamera,
    /// `--editor` requested the flat path and this runtime draws frames.
    pub active: bool,
    /// Grid snap in metres; 0 disables.
    pub snap_meters: f32,
    /// Yaw snap in radians; 0 disables.
    pub snap_yaw: f32,
    pub selection: Option<String>,
    /// Kind placed by `P`.
    pub place_kind: EntityKind,
    /// Archetype palette index for the current place kind.
    pub palette_index: usize,
    /// Records persisted by the last load/save, one per entity ID.
    base_ops: Vec<EditOp>,
    tombstone_kinds: BTreeMap<String, EntityKind>,
    edited: BTreeSet<String>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    status: String,
    /// Set when the on-disk patch was rejected (stale revision or schema).
    pub patch_rejected: Option<String>,
    /// Last auto-regeneration report.
    pub last_regen: Option<RegenReport>,
    /// Repository root owning the Python compilers, when discoverable.
    pub repo_root: Option<PathBuf>,
}

impl EditorRuntime {
    /// Loads the world, applies the committed patch (tombstones and un-baked
    /// placements) and refuses a stale patch without touching it.
    pub fn load(paths: EditorPaths, cohorts: &[CohortAnchorSource]) -> Result<Self, String> {
        let mut world = EditorWorld::load_from_paths(&paths.metamap, &paths.lots, cohorts)?;
        let mut base_ops = Vec::new();
        let mut patch_rejected = None;
        if paths.patch.exists() {
            match EditorOverrides::load(&paths.patch) {
                Ok(patch) => match world.apply(&patch, crate::editor::world::ApplyMode::TrustBaked)
                {
                    Ok(_) => base_ops = patch.ops.clone(),
                    Err(errors) => {
                        patch_rejected = Some(format!(
                            "patch rejected, not applied: {}",
                            errors
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join("; ")
                        ));
                    }
                },
                Err(err) => patch_rejected = Some(err),
            }
        }
        let repo_root = regen::find_repo_root();
        let status = match &patch_rejected {
            Some(reason) => reason.clone(),
            None => format!(
                "{} entities, revision {}",
                world.entities().count(),
                world.revision
            ),
        };
        Ok(Self {
            world,
            paths,
            camera: FreeCamera::default(),
            active: true,
            snap_meters: SNAP_METERS,
            snap_yaw: SNAP_YAW,
            selection: None,
            place_kind: EntityKind::Building,
            palette_index: 0,
            base_ops,
            tombstone_kinds: BTreeMap::new(),
            edited: BTreeSet::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            status,
            patch_rejected,
            last_regen: None,
            repo_root,
        })
    }

    /// Status line shown by the HUD.
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Replaces the status line (camera/snap toggles owned by the input layer).
    pub fn poke_status(&mut self, message: &str) {
        self.status = message.to_string();
    }

    /// True when a save would write something.
    pub fn is_dirty(&self) -> bool {
        !self.edited.is_empty() || !self.world.tombstones.is_empty()
    }

    /// Selected entity, if it still exists.
    pub fn selected(&self) -> Option<&EditorEntity> {
        self.selection
            .as_deref()
            .and_then(|id| self.world.entity(id))
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            entities: self.world.entities_snapshot(),
            tombstones: self.world.tombstones.clone(),
            edited: self.edited.clone(),
            base_ops: self.base_ops.clone(),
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

    fn restore(&mut self, snapshot: Snapshot) {
        self.world.restore(snapshot.entities, snapshot.tombstones);
        self.edited = snapshot.edited;
        self.base_ops = snapshot.base_ops;
        self.selection = snapshot.selection;
    }

    /// Undo the last operation.
    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo.pop() else {
            self.status = "nothing to undo".into();
            return false;
        };
        self.redo.push(self.snapshot());
        self.restore(snapshot);
        self.status = "undo".into();
        true
    }

    /// Redo the last undone operation.
    pub fn redo(&mut self) -> bool {
        let Some(snapshot) = self.redo.pop() else {
            self.status = "nothing to redo".into();
            return false;
        };
        self.undo.push(self.snapshot());
        self.restore(snapshot);
        self.status = "redo".into();
        true
    }

    /// Picks the nearest entity under the screen-centre crosshair.
    pub fn select_under_crosshair(&mut self, aspect: f32) -> Option<String> {
        let (origin, direction) = self.camera.center_ray(aspect);
        let picked = self.world.pick(origin, direction).map(|(id, _)| id);
        self.selection = picked.clone();
        self.status = match &picked {
            Some(id) => format!("selected {id}"),
            None => "nothing under the crosshair".into(),
        };
        picked
    }

    /// Selects `id` when it exists.
    pub fn select(&mut self, id: &str) -> bool {
        if self.world.entity(id).is_some() {
            self.selection = Some(id.to_string());
            self.status = format!("selected {id}");
            true
        } else {
            false
        }
    }

    /// Cycles the selection in ID order.
    pub fn select_next(&mut self) -> Option<String> {
        let ids: Vec<String> = self.world.entities().map(|e| e.id.clone()).collect();
        if ids.is_empty() {
            return None;
        }
        let next = match self
            .selection
            .as_ref()
            .and_then(|sel| ids.iter().position(|id| id == sel))
        {
            Some(index) => (index + 1) % ids.len(),
            None => 0,
        };
        self.selection = Some(ids[next].clone());
        Some(ids[next].clone())
    }

    /// Frames the camera on an entity for captures and inspection.
    pub fn focus_on(&mut self, id: &str) -> bool {
        let Some(entity) = self.world.entity(id) else {
            return false;
        };
        let aabb = entity.aabb();
        let center = (aabb.min + aabb.max) * 0.5;
        let radius = (aabb.max - aabb.min).length().max(6.0);
        self.camera.pos = center + Vec3::new(radius * 0.95, radius * 0.85, radius * 1.25);
        self.camera.yaw = yaw_towards(self.camera.pos, center);
        self.camera.pitch = -0.5;
        self.selection = Some(id.to_string());
        true
    }

    /// Nudges the selection by `delta` metres (snapped).
    pub fn nudge_selected(&mut self, delta: Vec3) -> bool {
        let Some(id) = self.selection.clone() else {
            return self.fail("nudge: nothing selected");
        };
        let step = self.snap_meters;
        let delta = snap_vec3(delta, step);
        if delta == Vec3::ZERO {
            return false;
        }
        self.push_undo();
        let Some(entity) = self.world.entity_mut(&id) else {
            return false;
        };
        entity.pos = snap_vec3(entity.pos + delta, step);
        if entity.kind == EntityKind::Roadway {
            for point in &mut entity.points {
                *point = snap_vec3(*point + delta, step);
            }
        }
        self.edited.insert(id);
        self.status = format!("moved by {delta:?}");
        true
    }

    /// Rotates the selection by `delta` radians (snapped).
    pub fn rotate_selected(&mut self, delta: f32) -> bool {
        let Some(id) = self.selection.clone() else {
            return self.fail("rotate: nothing selected");
        };
        let yaw_step = self.snap_yaw;
        self.push_undo();
        let Some(entity) = self.world.entity_mut(&id) else {
            return false;
        };
        let old = entity.yaw;
        let new_yaw = snap_scalar(old + delta, yaw_step);
        let applied = new_yaw - old;
        entity.yaw = new_yaw;
        if entity.kind == EntityKind::Roadway {
            let center = polyline_center(&entity.points);
            let rotation = Mat4::from_rotation_y(applied);
            for point in &mut entity.points {
                *point = center + rotation.transform_vector3(*point - center);
            }
        }
        self.edited.insert(id);
        self.status = format!("yaw {:.1} deg", new_yaw.to_degrees());
        true
    }

    /// Scales the selection by `factor` (buildings, walkways, roadways).
    pub fn scale_selected(&mut self, factor: f32) -> bool {
        let Some(id) = self.selection.clone() else {
            return self.fail("scale: nothing selected");
        };
        if (factor - 1.0).abs() < 1e-4 {
            return false;
        }
        let Some(kind) = self.world.entity(&id).map(|entity| entity.kind) else {
            return false;
        };
        if matches!(kind, EntityKind::ParkedCar | EntityKind::CohortAnchor) {
            return self.fail("scale: only buildings, walkways and roadways");
        }
        self.push_undo();
        let Some(entity) = self.world.entity_mut(&id) else {
            return false;
        };
        match entity.kind {
            EntityKind::Building => {
                entity.size *= glam::Vec2::new(factor, factor);
                entity.height = (entity.height * factor).max(0.2);
            }
            EntityKind::Walkway => {
                entity.size.x = (entity.size.x * factor).max(0.2);
                entity.size.y = (entity.size.y * factor).max(0.05);
            }
            EntityKind::Roadway => {
                let center = polyline_center(&entity.points);
                for point in &mut entity.points {
                    let offset = *point - center;
                    *point = center + Vec3::new(offset.x * factor, 0.0, offset.z * factor);
                }
            }
            _ => {}
        }
        entity.scale *= factor;
        self.edited.insert(id);
        self.status = format!("scale x{factor:.2}");
        true
    }

    /// Deletes the selection, leaving a tombstone in the patch.
    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selection.clone() else {
            return self.fail("delete: nothing selected");
        };
        let Some(kind) = self.world.entity(&id).map(|entity| entity.kind) else {
            return false;
        };
        self.push_undo();
        self.world.remove(&id);
        self.tombstone_kinds.insert(id.clone(), kind);
        self.edited.remove(&id);
        self.selection = None;
        self.status = format!("deleted {id} (tombstone)");
        true
    }

    /// Places a new entity of the active palette kind at the ground point under
    /// the crosshair.
    pub fn place_under_crosshair(&mut self, aspect: f32) -> Option<String> {
        let point = self.camera.ground_point(aspect, 0.0)?;
        let pos = snap_vec3(Vec3::new(point.x, 0.0, point.z), self.snap_meters);
        let yaw = snap_scalar(self.camera.yaw, self.snap_yaw);
        let id = self.next_placed_id(self.place_kind);
        let mut entity = EditorEntity {
            id: id.clone(),
            kind: self.place_kind,
            archetype: None,
            district: self.nearest_district(pos).or(Some(DistrictId::SheungWan)),
            cohort: None,
            class: None,
            pos,
            yaw,
            size: glam::Vec2::ZERO,
            height: 0.0,
            radius: 0.0,
            points: Vec::new(),
            width: 4.0,
            scale: Vec3::ONE,
            baked: false,
        };
        match entity.kind {
            EntityKind::Building => {
                let archetype = crate::editor::world::BUILDING_PALETTE
                    [self.palette_index % crate::editor::world::BUILDING_PALETTE.len()]
                .to_string();
                let (width, depth, _floors, height) = archetype_default_shape(&archetype);
                entity.archetype = Some(archetype);
                entity.size = glam::Vec2::new(width, depth);
                entity.height = height;
            }
            EntityKind::Walkway => {
                entity.size = glam::Vec2::new(12.0, 2.4);
            }
            EntityKind::Roadway => {
                entity.class = Some(RoadClass::SideStreet);
                entity.points = vec![
                    pos + Vec3::new(-8.0, 0.0, 0.0),
                    pos + Vec3::new(8.0, 0.0, 0.0),
                ];
            }
            EntityKind::ParkedCar => {
                entity.archetype = Some(
                    crate::editor::world::CAR_PALETTE
                        [self.palette_index % crate::editor::world::CAR_PALETTE.len()]
                    .to_string(),
                );
            }
            EntityKind::CohortAnchor => {
                entity.cohort = Some("dragons".into());
                entity.radius = 12.0;
            }
        }
        self.push_undo();
        self.world.insert(entity);
        self.edited.insert(id.clone());
        self.selection = Some(id.clone());
        self.status = format!("placed {id}");
        Some(id)
    }

    /// Cycles the placement kind (`1..5`).
    pub fn set_place_kind(&mut self, kind: EntityKind) {
        self.place_kind = kind;
        self.palette_index = 0;
        self.status = format!("place kind: {}", kind_wire(kind));
    }

    /// Cycles the archetype palette for the active kind.
    pub fn cycle_palette(&mut self) {
        self.palette_index = self.palette_index.wrapping_add(1);
        self.status = format!("palette #{}", self.palette_index);
    }

    fn next_placed_id(&self, kind: EntityKind) -> String {
        let prefix = match kind {
            EntityKind::Building => "new_bldg",
            EntityKind::Walkway => "new_walk",
            EntityKind::Roadway => "new_road",
            EntityKind::ParkedCar => "new_car",
            EntityKind::CohortAnchor => "new_coh",
        };
        for index in 1.. {
            let candidate = format!("{prefix}_{index:04}");
            if self.world.entity(&candidate).is_none() {
                return candidate;
            }
        }
        unreachable!()
    }

    fn nearest_district(&self, pos: Vec3) -> Option<DistrictId> {
        self.world
            .entities()
            .filter(|entity| entity.district.is_some())
            .min_by(|a, b| {
                a.pos
                    .distance_squared(pos)
                    .total_cmp(&b.pos.distance_squared(pos))
            })
            .and_then(|entity| entity.district)
    }

    fn fail(&mut self, message: &str) -> bool {
        self.status = message.to_string();
        false
    }

    /// Builds the canonical patch for the current state.
    pub fn build_patch(&self) -> EditorOverrides {
        let mut ops: BTreeMap<String, EditOp> = self
            .base_ops
            .iter()
            .map(|op| (op.id.clone(), op.clone()))
            .collect();
        for id in &self.edited {
            match self.world.entity(id) {
                Some(entity) => {
                    ops.insert(id.clone(), entity.to_place_op());
                }
                None => {
                    let kind = self
                        .tombstone_kinds
                        .get(id)
                        .copied()
                        .or_else(|| ops.get(id).map(|op| op.kind))
                        .unwrap_or(EntityKind::Building);
                    ops.insert(id.clone(), EditOp::delete(id.clone(), kind));
                }
            }
        }
        for id in &self.world.tombstones {
            let kind = self
                .tombstone_kinds
                .get(id)
                .copied()
                .or_else(|| ops.get(id).map(|op| op.kind))
                .unwrap_or(EntityKind::Building);
            ops.insert(id.clone(), EditOp::delete(id.clone(), kind));
        }
        EditorOverrides {
            schema_version: SCHEMA_VERSION,
            generated_by: GENERATED_BY.to_string(),
            base_layout_revision: self.world.revision.clone(),
            ops: ops.into_values().collect(),
        }
    }

    /// Validates and atomically writes the patch, keeping a `.bak` recovery copy.
    pub fn save(&mut self) -> Result<PathBuf, String> {
        if !self.is_dirty() {
            self.status = "save: no pending edits".into();
            return Err(self.status.clone());
        }
        let document = self.build_patch();
        document.validate(&self.world.targets()).map_err(|errors| {
            let message = errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ");
            self.status = format!("save rejected: {message}");
            message
        })?;
        crate::editor::atomic_write(&self.paths.patch, &document.to_canonical_json())?;
        self.base_ops = document.ops.clone();
        self.edited.clear();
        self.world.tombstones.clear();
        self.patch_rejected = None;
        self.status = format!(
            "saved {} ops to {}",
            document.ops.len(),
            self.paths.patch.display()
        );
        Ok(self.paths.patch.clone())
    }

    /// Saves, then runs both Python compilers and surfaces the result.
    pub fn save_and_regenerate(&mut self) -> RegenReport {
        if let Err(err) = self.save() {
            return RegenReport {
                ok: false,
                revision: self.world.revision.clone(),
                lines: vec![format!("save failed: {err}")],
            };
        }
        self.regenerate()
    }

    /// Runs the world compilers without saving.
    pub fn regenerate(&mut self) -> RegenReport {
        let report = match self.repo_root.clone() {
            Some(root) => {
                if !self.paths.patch.exists() {
                    RegenReport {
                        ok: false,
                        revision: self.world.revision.clone(),
                        lines: vec!["no editor_overrides.json to apply".into()],
                    }
                } else {
                    regen::regenerate(&root, &self.paths.patch)
                }
            }
            None => RegenReport {
                ok: false,
                revision: self.world.revision.clone(),
                lines: vec![
                    "tools tree not found; run python3 tools/build_hk_metamap.py --overrides <patch>"
                        .into(),
                ],
            },
        };
        self.status = format!("regen: {}", report.summary());
        self.last_regen = Some(report.clone());
        if report.ok {
            self.reload_after_bake();
        }
        report
    }

    fn reload_after_bake(&mut self) {
        let selection = self.selection.clone();
        if self.reload().is_err() {
            return;
        }
        if let Some(id) = selection {
            self.selection = self.world.entity(&id).map(|_| id);
        }
    }

    /// Reloads the documents and re-applies the patch (tombstones and un-baked
    /// placements). Pending unsaved edits are discarded.
    pub fn reload(&mut self) -> Result<(), String> {
        let cohorts = cohort_sources();
        let mut world =
            EditorWorld::load_from_paths(&self.paths.metamap, &self.paths.lots, &cohorts)?;
        let mut base_ops = Vec::new();
        let mut rejected = None;
        if self.paths.patch.exists() {
            match EditorOverrides::load(&self.paths.patch) {
                Ok(patch) => match world.apply(&patch, crate::editor::world::ApplyMode::TrustBaked)
                {
                    Ok(_) => base_ops = patch.ops.clone(),
                    Err(errors) => {
                        rejected = Some(format!(
                            "patch rejected, not applied: {}",
                            errors
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join("; ")
                        ));
                    }
                },
                Err(err) => rejected = Some(err),
            }
        }
        self.world = world;
        self.base_ops = base_ops;
        self.edited.clear();
        self.tombstone_kinds.clear();
        self.patch_rejected = rejected;
        self.status = format!(
            "reloaded {} ({} entities)",
            self.world.revision,
            self.world.entities().count()
        );
        Ok(())
    }

    /// Flat-lit proxy draws for every entity (selected one tinted hot).
    pub fn draws(&self, mesh_id: usize, material_id: usize) -> Vec<DrawCmd> {
        let mut draws = Vec::with_capacity(self.world.entities().count() + 64);
        for entity in self.world.entities() {
            let selected = self.selection.as_deref() == Some(entity.id.as_str());
            match entity.kind {
                EntityKind::Roadway => {
                    for pair in entity.points.windows(2) {
                        let (a, b) = (pair[0], pair[1]);
                        let delta = b - a;
                        let length = delta.length();
                        if length < 1e-3 {
                            continue;
                        }
                        let yaw = (-delta.z).atan2(delta.x);
                        let model = Mat4::from_translation((a + b) * 0.5 + Vec3::Y * 0.04)
                            * Mat4::from_rotation_y(yaw)
                            * Mat4::from_scale(Vec3::new(length, 0.08, entity.width.max(1.0)));
                        draws.push(draw(mesh_id, material_id, model, tint(entity, selected)));
                    }
                }
                EntityKind::ParkedCar => {
                    let model = entity.proxy_model();
                    draws.push(draw(mesh_id, material_id, model, tint(entity, selected)));
                }
                _ => {
                    let model = entity.proxy_model();
                    draws.push(draw(mesh_id, material_id, model, tint(entity, selected)));
                }
            }
        }
        draws
    }

    /// Grid, selection outline and gizmo for the flat path.
    pub fn overlays(&self) -> FlatOverlays {
        let mut overlays = FlatOverlays::default();
        let center = self
            .selected()
            .map(|entity| entity.pos)
            .unwrap_or(self.camera.pos);
        overlays.grid = Some(FlatGrid::new(Vec3::new(center.x, 0.0, center.z), 40.0));
        if let Some(entity) = self.selected() {
            overlays.push_selection(entity.aabb());
            overlays.gizmo = Some(AxisGizmo {
                origin: entity.pos + Vec3::Y * 0.1,
                length_m: 3.0,
            });
        }
        overlays
    }

    /// Selection envelope for the inspector / capture assertions.
    pub fn selection_aabb(&self) -> Option<Aabb> {
        self.selected().map(EditorEntity::aabb)
    }

    /// Inspector + state lines for the 2D HUD.
    pub fn hud_lines(&self) -> Vec<String> {
        let mut lines = vec![
            format!(
                "HAMMER EDITOR  rev {}  {}  {}",
                self.world.revision,
                if self.snap_meters > 0.0 {
                    format!(
                        "snap {:.1} m / {:.0} deg",
                        self.snap_meters,
                        self.snap_yaw.to_degrees()
                    )
                } else {
                    "snap OFF".to_string()
                },
                if self.is_dirty() {
                    "*UNSAVED*"
                } else {
                    "saved"
                },
            ),
            format!(
                "place [{}] {}{}",
                kind_wire(self.place_kind),
                match self.place_kind {
                    EntityKind::Building =>
                        crate::editor::world::BUILDING_PALETTE
                            [self.palette_index % crate::editor::world::BUILDING_PALETTE.len()],
                    EntityKind::ParkedCar =>
                        crate::editor::world::CAR_PALETTE
                            [self.palette_index % crate::editor::world::CAR_PALETTE.len()],
                    _ => "-",
                },
                if self.camera.ortho { "  TOP-DOWN" } else { "" },
            ),
        ];
        match self.selected() {
            Some(entity) => {
                lines.push(format!(
                    "{}  {}  {}  arch {}  {}",
                    entity.id,
                    entity.label(),
                    if entity.baked { "baked" } else { "pending" },
                    entity.archetype.as_deref().unwrap_or("-"),
                    entity
                        .district
                        .map(|district| district.label())
                        .unwrap_or("-"),
                ));
                lines.push(format!(
                    "pos ({:.2}, {:.2}, {:.2})  yaw {:.1} deg  scale ({:.2}, {:.2}, {:.2})",
                    entity.pos.x,
                    entity.pos.y,
                    entity.pos.z,
                    entity.yaw.to_degrees(),
                    entity.scale.x,
                    entity.scale.y,
                    entity.scale.z,
                ));
                lines.push(match entity.kind {
                    EntityKind::Building => format!(
                        "footprint {:.1} x {:.1} m  height {:.1} m",
                        entity.size.x, entity.size.y, entity.height
                    ),
                    EntityKind::Walkway => format!(
                        "length {:.1} m  width {:.1} m",
                        entity.size.x, entity.size.y
                    ),
                    EntityKind::Roadway => format!(
                        "{} points  class {}  width {:.1} m",
                        entity.points.len(),
                        entity.class.map(RoadClass::label).unwrap_or("side_street"),
                        entity.width
                    ),
                    EntityKind::ParkedCar => {
                        format!("car {}", entity.archetype.as_deref().unwrap_or("-"))
                    }
                    EntityKind::CohortAnchor => format!(
                        "cohort {}  radius {:.1} m",
                        entity.cohort.as_deref().unwrap_or("-"),
                        entity.radius
                    ),
                });
            }
            None => lines.push("no selection - click to select, Tab cycles".into()),
        }
        lines.push(format!("status: {}", self.status));
        if let Some(report) = &self.last_regen {
            for line in report.lines.iter().rev().take(2).rev() {
                lines.push(format!("regen: {line}"));
            }
        }
        lines.push(
            "LMB select  P place  Del delete  Ctrl+WASD/QE nudge  Ctrl+R/F yaw  Ctrl+/- scale  G snap  O top  F5 save+regen  F6 reload  F8 regen  Ctrl+Z/Y undo/redo  F1 exit"
                .into(),
        );
        lines
    }

    /// Creates the patch-only walkway/cohort records for a test fixture.
    #[cfg(test)]
    pub fn insert_for_test(&mut self, entity: EditorEntity) {
        self.world.insert(entity);
    }
}

fn draw(mesh_id: usize, material_id: usize, model: Mat4, tint: Vec3) -> DrawCmd {
    DrawCmd {
        mesh_id,
        material_id,
        model,
        tint,
        snow_weight: 0.0,
        cast_shadow: false,
    }
}

fn tint(entity: &EditorEntity, selected: bool) -> Vec3 {
    let base = match entity.kind {
        EntityKind::Building => Vec3::new(0.62, 0.68, 0.78),
        EntityKind::Walkway => Vec3::new(0.35, 0.80, 0.72),
        EntityKind::Roadway => Vec3::new(0.24, 0.26, 0.31),
        EntityKind::ParkedCar => Vec3::new(0.95, 0.55, 0.20),
        EntityKind::CohortAnchor => Vec3::new(0.85, 0.25, 0.75),
    };
    if selected {
        (base * 1.35 + Vec3::new(0.35, 0.30, 0.05)).min(Vec3::splat(2.0))
    } else if entity.baked {
        base
    } else {
        base * 0.6 + Vec3::new(0.25, 0.18, 0.0)
    }
}

fn polyline_center(points: &[Vec3]) -> Vec3 {
    if points.is_empty() {
        return Vec3::ZERO;
    }
    points.iter().copied().sum::<Vec3>() / points.len() as f32
}

fn yaw_towards(from: Vec3, to: Vec3) -> f32 {
    let delta = to - from;
    (-delta.x).atan2(-delta.z)
}

fn kind_wire(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Building => "building",
        EntityKind::Walkway => "walkway",
        EntityKind::Roadway => "roadway",
        EntityKind::ParkedCar => "parked_car",
        EntityKind::CohortAnchor => "cohort_anchor",
    }
}

/// GTA cohort anchors exposed to the editor. `--editor` is the only caller, so
/// the gameplay catalogue stays the single source of truth.
pub fn cohort_sources() -> Vec<CohortAnchorSource> {
    crate::modes::gang_cohort_specs()
        .into_iter()
        .map(|spec| CohortAnchorSource {
            id: spec.anchor_id.to_string(),
            cohort: spec.faction.as_wire().to_string(),
            pos: Vec3::from(spec.pos),
            yaw: 0.0,
            radius: 14.0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::world::EditorWorld;
    use crate::editor::{EditVerb, Quantized};
    use std::path::{Path, PathBuf};

    fn map_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/maps/hk_downtown")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gtcsa-editor-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn runtime(tag: &str) -> (EditorRuntime, PathBuf) {
        let dir = temp_dir(tag);
        let paths = EditorPaths {
            patch: dir.join("editor_overrides.json"),
            metamap: map_dir().join("metamap.json"),
            lots: map_dir().join("building_lots.json"),
        };
        let runtime = EditorRuntime::load(paths, &[]).expect("runtime loads committed world");
        (runtime, dir)
    }

    fn first_building(runtime: &EditorRuntime) -> String {
        runtime
            .world
            .entities()
            .find(|entity| entity.kind == EntityKind::Building)
            .map(|entity| entity.id.clone())
            .expect("a generated building")
    }

    #[test]
    fn selection_nudge_and_undo_are_reversible() {
        let (mut runtime, _dir) = runtime("undo");
        let id = first_building(&runtime);
        assert!(runtime.select(&id));
        let start = runtime.selected().unwrap().pos;
        assert!(runtime.nudge_selected(Vec3::new(3.2, 0.0, 0.0)));
        let moved = runtime.selected().unwrap().pos;
        let expected_x = crate::editor::world::snap_scalar(start.x + 3.2, SNAP_METERS);
        assert!((moved.x - expected_x).abs() < 1e-4);
        assert!(runtime.is_dirty());
        assert!(runtime.undo());
        assert!((runtime.selected().unwrap().pos.x - start.x).abs() < 1e-6);
        assert!(runtime.redo());
        assert!((runtime.selected().unwrap().pos.x - expected_x).abs() < 1e-4);
    }

    #[test]
    fn rotate_and_scale_are_snapped_and_composed() {
        let (mut runtime, _dir) = runtime("transform");
        let id = first_building(&runtime);
        runtime.select(&id);
        let start = runtime.selected().unwrap().clone();
        assert!(runtime.rotate_selected(0.30));
        let yaw = runtime.selected().unwrap().yaw;
        assert!(
            (yaw - SNAP_YAW).abs() < 1e-5,
            "absolute yaw snaps to 15 deg"
        );
        assert!(runtime.scale_selected(1.1));
        assert!(runtime.scale_selected(1.1));
        let scaled = runtime.selected().unwrap();
        assert!((scaled.scale.x - 1.21).abs() < 1e-4);
        assert!((scaled.size.x - start.size.x * 1.21).abs() < 1e-2);
    }

    #[test]
    fn save_writes_canonical_resolved_ops_and_a_recovery_copy() {
        let (mut runtime, dir) = runtime("save");
        let id = first_building(&runtime);
        runtime.select(&id);
        runtime.nudge_selected(Vec3::new(1.5, 0.0, -1.5));
        let patch = runtime.save().expect("first save");
        let first = std::fs::read_to_string(&patch).unwrap();
        assert!(first.ends_with('\n'));
        let document = EditorOverrides::parse(&first).expect("canonical patch parses");
        assert_eq!(document.ops.len(), 1);
        assert_eq!(document.ops[0].op, EditVerb::Place);
        assert_eq!(document.ops[0].id, id);
        assert_eq!(document.base_layout_revision, runtime.world.revision);
        assert_eq!(document.to_canonical_json(), first, "save is canonical");

        runtime.nudge_selected(Vec3::new(0.5, 0.0, 0.0));
        runtime.save().expect("second save");
        let backup = Path::new(&patch).with_extension("json.bak");
        assert!(backup.is_file(), "previous patch kept for recovery");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), first);
        assert!(!Path::new(&patch).with_extension("json.tmp").exists());
        let _ = dir;
    }

    #[test]
    fn delete_writes_a_tombstone_and_removes_the_entity() {
        let (mut runtime, _dir) = runtime("tombstone");
        let id = first_building(&runtime);
        runtime.select(&id);
        assert!(runtime.delete_selected());
        assert!(runtime.world.entity(&id).is_none());
        runtime.save().expect("tombstone saves");
        let document = EditorOverrides::load(&runtime.paths.patch).unwrap();
        assert_eq!(document.ops.len(), 1);
        assert_eq!(document.ops[0].id, id);
        assert_eq!(document.ops[0].op, EditVerb::Delete);
        assert_eq!(document.ops[0].kind, EntityKind::Building);
    }

    #[test]
    fn stale_patch_is_rejected_and_never_applied() {
        let dir = temp_dir("stale");
        let patch = dir.join("editor_overrides.json");
        let world = EditorWorld::load_from_paths(
            &map_dir().join("metamap.json"),
            &map_dir().join("building_lots.json"),
            &[],
        )
        .unwrap();
        let building = world
            .entities()
            .find(|entity| entity.kind == EntityKind::Building)
            .cloned()
            .unwrap();
        let mut document = EditorOverrides::new("layout-0000000000000000");
        let mut op = EditOp::delete(&building.id, EntityKind::Building);
        op.op = EditVerb::Move;
        op.pos = Some([
            Quantized::new(building.pos.x as f64 + 10.0),
            Quantized::new(0.0),
            Quantized::new(building.pos.z as f64),
        ]);
        document.ops.push(op);
        std::fs::write(&patch, document.to_canonical_json()).unwrap();

        let runtime = EditorRuntime::load(
            EditorPaths {
                patch: patch.clone(),
                metamap: map_dir().join("metamap.json"),
                lots: map_dir().join("building_lots.json"),
            },
            &[],
        )
        .unwrap();
        assert!(
            runtime.patch_rejected.is_some(),
            "stale revision surfaces a rejection"
        );
        let loaded = EditorRuntime::load(
            EditorPaths {
                patch,
                metamap: map_dir().join("metamap.json"),
                lots: map_dir().join("building_lots.json"),
            },
            &[],
        )
        .unwrap();
        assert_eq!(
            loaded.world.entity(&building.id).unwrap().pos,
            building.pos,
            "a stale patch is not applied"
        );
    }

    #[test]
    fn place_creates_a_stable_pending_entity() {
        let (mut runtime, _dir) = runtime("place");
        runtime.set_place_kind(EntityKind::Walkway);
        runtime.camera.pos = Vec3::new(12.0, 20.0, 30.0);
        runtime.camera.pitch = -1.5;
        let id = runtime
            .place_under_crosshair(16.0 / 9.0)
            .expect("ground hit");
        assert!(id.starts_with("new_walk_"));
        let entity = runtime.world.entity(&id).unwrap();
        assert!(!entity.baked);
        assert_eq!(entity.kind, EntityKind::Walkway);
        runtime.save().expect("placed entity saves");
        let document = EditorOverrides::load(&runtime.paths.patch).unwrap();
        assert_eq!(document.ops[0].id, id);
        assert_eq!(document.ops[0].op, EditVerb::Place);
        assert_eq!(document.ops[0].kind, EntityKind::Walkway);
    }

    #[test]
    fn editor_hud_names_the_selected_entity_and_revision() {
        let (mut runtime, _dir) = runtime("hud");
        let id = first_building(&runtime);
        runtime.select(&id);
        let lines = runtime.hud_lines();
        assert!(lines[0].contains("HAMMER EDITOR"));
        assert!(lines[0].contains(&runtime.world.revision));
        assert!(lines.iter().any(|line| line.contains(&id)));
        assert!(
            lines
                .iter()
                .any(|line| line.contains("grid") || line.contains("snap"))
        );
    }

    #[test]
    fn regeneration_with_overrides_is_deterministic() {
        let Some(root) = regen::find_repo_root() else {
            eprintln!("skip regeneration_with_overrides_is_deterministic: tools tree not found");
            return;
        };
        if std::process::Command::new("python3")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("skip regeneration_with_overrides_is_deterministic: no python3");
            return;
        }
        let (runtime, dir) = runtime("regen");
        let lots_text = std::fs::read_to_string(map_dir().join("building_lots.json")).unwrap();
        let lots: crate::city_chunks::BuildingLotsDocument =
            serde_json::from_str(&lots_text).unwrap();
        // Pick a generated lot with room to move 1 m to the right inside its chunk.
        let mut chosen = None;
        for chunk in lots.generated_chunks() {
            for lot in &chunk.lots {
                let origin_x = chunk.cx as f32 * crate::editor::world::CHUNK_SIZE_M;
                if lot.center[0] + lot.size[0] * 0.5 + 1.5
                    < origin_x + crate::editor::world::CHUNK_SIZE_M
                {
                    chosen = Some((chunk.cx, chunk.cz, lot.clone()));
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        let (cx, cz, lot) = chosen.expect("a movable lot");
        let id = format!("lot:{cx}:{cz}:{}", lot.id);
        let mut op = EditOp::delete(&id, EntityKind::Building);
        op.op = EditVerb::Move;
        op.archetype = Some(lot.archetype.clone());
        op.pos = Some([
            Quantized::new(f64::from(lot.center[0] + 1.0)),
            Quantized::new(0.0),
            Quantized::new(f64::from(lot.center[1])),
        ]);
        let mut document = EditorOverrides::new(runtime.world.revision.clone());
        document.ops.push(op);
        let patch = dir.join("editor_overrides.json");
        std::fs::write(&patch, document.to_canonical_json()).unwrap();

        let run = |out: &Path| {
            let output = std::process::Command::new("python3")
                .arg(root.join("tools/build_hk_chunks.py"))
                .arg("--overrides")
                .arg(&patch)
                .arg("--out")
                .arg(out)
                .current_dir(&root)
                .output()
                .expect("python3 runs");
            assert!(
                output.status.success(),
                "chunks regen failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            std::fs::read_to_string(out).unwrap()
        };
        let first = run(&dir.join("lots_a.json"));
        let second = run(&dir.join("lots_b.json"));
        assert_eq!(first, second, "two regeneration runs are byte-identical");

        let regenerated: crate::city_chunks::BuildingLotsDocument =
            serde_json::from_str(&first).unwrap();
        let moved = regenerated
            .chunk(cx, cz)
            .and_then(|chunk| chunk.lots.iter().find(|row| row.id == lot.id))
            .expect("the lot stays in its source chunk");
        assert!(
            (moved.center[0] - (lot.center[0] + 1.0)).abs() < 1e-3,
            "the move reached the regenerated document"
        );
    }
}
