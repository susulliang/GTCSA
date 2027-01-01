//! `editor_overrides.json` schema v1 (v0.2.4 Workstream W0-2).
//!
//! The contract shared by the in-game editor (`--editor`), the game's layout
//! compiler and the Python generators. It persists one **resolved** edit per
//! entity ID — the final absolute transform or points, or a delete tombstone —
//! never the chronological undo stack, because sorting a command history would
//! change its meaning.
//!
//! Canonical form: `schema_version`, `generated_by`, `base_layout_revision`,
//! then `ops` sorted by `id`; every metre/radian value rounded to `1e-4`;
//! `-0.0` written as `0.0`; absent optional members omitted.
#![allow(dead_code)] // consumers land with the E (editor) and D (compiler) merges

pub mod cq_editor;
pub mod regen;
pub mod runtime;
pub mod world;

use crate::metamap::schema::{DistrictId, RoadClass};
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};
use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

/// Schema version written by v0.2.4 tooling.
pub const SCHEMA_VERSION: u32 = 1;
/// `generated_by` string the in-game editor writes.
pub const GENERATED_BY: &str = "GTCSA in-game editor (--editor)";
/// Canonical precision for metres and radians.
pub const CANONICAL_PRECISION: f64 = 1e-4;
const ROUND_SCALE: f64 = 1e4;

/// A metre/radian value stored at the canonical `1e-4` precision.
///
/// Deserialization rounds once, so parse → serialize is stable. Serialization
/// rounds again so hand-edited files still emit canonical text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quantized(f64);

impl Quantized {
    /// Rounds `value` to the canonical precision (`-0.0` becomes `0.0`).
    pub fn new(value: f64) -> Self {
        Self(round_canonical(value))
    }

    /// The rounded value.
    pub fn get(self) -> f64 {
        round_canonical(self.0)
    }

    /// The rounded value as the engine's `f32`.
    pub fn as_f32(self) -> f32 {
        self.get() as f32
    }

    /// False for NaN and the infinities.
    pub fn is_finite(self) -> bool {
        self.0.is_finite()
    }
}

impl From<f64> for Quantized {
    fn from(value: f64) -> Self {
        Self::new(value)
    }
}

impl Serialize for Quantized {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(round_canonical(self.0))
    }
}

impl<'de> Deserialize<'de> for Quantized {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = f64::deserialize(deserializer)?;
        if !value.is_finite() {
            return Err(de::Error::custom("value must be a finite number"));
        }
        Ok(Self::new(value))
    }
}

fn round_canonical(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let rounded = (value * ROUND_SCALE).round() / ROUND_SCALE;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// Persisted operation verb.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditVerb {
    /// Spawn a new entity at an absolute transform.
    Place,
    /// Replace the absolute position of an existing entity.
    Move,
    /// Replace the absolute yaw of an existing entity.
    Rotate,
    /// Replace the absolute scale of an existing entity.
    Scale,
    /// Tombstone: the entity is removed from the compiled layout.
    Delete,
}

/// Entity family an operation targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    /// Building lot / hero building mass.
    Building,
    /// Walkway segment.
    Walkway,
    /// Roadway centreline.
    Roadway,
    /// Parked-car slot.
    ParkedCar,
    /// Gang cohort anchor.
    CohortAnchor,
}

/// One resolved edit. Exactly the members that apply are present; the validator
/// requires the members each `(op, kind)` needs and rejects anything non-finite.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditOp {
    /// Stable entity ID, assigned once and never derived from position or index.
    pub id: String,
    /// What the record does.
    pub op: EditVerb,
    /// What the record edits.
    pub kind: EntityKind,
    /// Optional sub-element inside the entity (endpoint / entrance ID).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Building or parked-car archetype.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archetype: Option<String>,
    /// District the placed building belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub district: Option<DistrictId>,
    /// Cohort ID for `cohort_anchor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cohort: Option<String>,
    /// Road taxonomy for `roadway`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<RoadClass>,
    /// Absolute position in metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[Quantized; 3]>,
    /// Absolute yaw in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw_rad: Option<Quantized>,
    /// Absolute scale; every component must stay positive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<[Quantized; 3]>,
    /// Walkway length in metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_m: Option<Quantized>,
    /// Walkway width in metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_m: Option<Quantized>,
    /// Cohort anchor radius in metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_m: Option<Quantized>,
    /// Roadway centreline points in metres, at least two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[Quantized; 3]>>,
}

impl EditOp {
    /// Tombstone for `id`.
    pub fn delete(id: impl Into<String>, kind: EntityKind) -> Self {
        Self {
            id: id.into(),
            op: EditVerb::Delete,
            kind,
            target: None,
            archetype: None,
            district: None,
            cohort: None,
            class: None,
            pos: None,
            yaw_rad: None,
            scale: None,
            length_m: None,
            width_m: None,
            radius_m: None,
            points: None,
        }
    }

    fn required(&self, errors: &mut Vec<OverrideError>, field: &'static str, present: bool) {
        if !present {
            errors.push(OverrideError::MissingField {
                id: self.id.clone(),
                field,
            });
        }
    }

    /// Per-record structural checks: required members and positive lengths.
    fn validate_payload(&self, errors: &mut Vec<OverrideError>) {
        let mut non_finite = |field: &'static str, values: &[Quantized]| {
            if values.iter().any(|value| !value.is_finite()) {
                errors.push(OverrideError::NonFinite {
                    id: self.id.clone(),
                    field,
                });
            }
        };
        if let Some(pos) = &self.pos {
            non_finite("pos", pos);
        }
        if let Some(yaw) = self.yaw_rad {
            non_finite("yaw_rad", std::slice::from_ref(&yaw));
        }
        if let Some(scale) = &self.scale {
            non_finite("scale", scale);
        }
        for (field, value) in [
            ("length_m", self.length_m),
            ("width_m", self.width_m),
            ("radius_m", self.radius_m),
        ] {
            if let Some(value) = value {
                non_finite(field, std::slice::from_ref(&value));
            }
        }
        if let Some(points) = &self.points {
            let flat: Vec<Quantized> = points.iter().flatten().copied().collect();
            non_finite("points", &flat);
        }

        if let Some(scale) = self.scale {
            if scale
                .iter()
                .any(|component| component.is_finite() && component.get() <= 0.0)
            {
                errors.push(OverrideError::NonPositive {
                    id: self.id.clone(),
                    field: "scale",
                });
            }
        }
        for (field, value) in [
            ("length_m", self.length_m),
            ("width_m", self.width_m),
            ("radius_m", self.radius_m),
        ] {
            if value.is_some_and(|value| value.is_finite() && value.get() <= 0.0) {
                errors.push(OverrideError::NonPositive {
                    id: self.id.clone(),
                    field,
                });
            }
        }

        match self.op {
            EditVerb::Delete => {}
            EditVerb::Move => {
                if self.kind == EntityKind::Roadway {
                    self.required(errors, "points", self.points.is_some());
                } else {
                    self.required(errors, "pos", self.pos.is_some());
                }
            }
            EditVerb::Rotate => self.required(errors, "yaw_rad", self.yaw_rad.is_some()),
            EditVerb::Scale => self.required(errors, "scale", self.scale.is_some()),
            EditVerb::Place => match self.kind {
                EntityKind::Building => {
                    self.required(errors, "archetype", self.archetype.is_some());
                    self.required(errors, "district", self.district.is_some());
                    self.required(errors, "pos", self.pos.is_some());
                    self.required(errors, "yaw_rad", self.yaw_rad.is_some());
                    self.required(errors, "scale", self.scale.is_some());
                }
                EntityKind::Walkway => {
                    self.required(errors, "pos", self.pos.is_some());
                    self.required(errors, "yaw_rad", self.yaw_rad.is_some());
                    self.required(errors, "length_m", self.length_m.is_some());
                    self.required(errors, "width_m", self.width_m.is_some());
                }
                EntityKind::Roadway => {
                    self.required(errors, "class", self.class.is_some());
                    self.required(errors, "points", self.points.is_some());
                }
                EntityKind::ParkedCar => {
                    self.required(errors, "archetype", self.archetype.is_some());
                    self.required(errors, "pos", self.pos.is_some());
                    self.required(errors, "yaw_rad", self.yaw_rad.is_some());
                }
                EntityKind::CohortAnchor => {
                    self.required(errors, "cohort", self.cohort.is_some());
                    self.required(errors, "pos", self.pos.is_some());
                    self.required(errors, "yaw_rad", self.yaw_rad.is_some());
                    self.required(errors, "radius_m", self.radius_m.is_some());
                }
            },
        }
        if self.points.as_ref().is_some_and(|points| points.len() < 2) {
            errors.push(OverrideError::DegenerateRoadway {
                id: self.id.clone(),
            });
        }
    }
}

/// What the save path does with one retired or re-spelled id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveRule {
    /// Same entity, compiled spelling: the op stays valid as written and the
    /// report records the compiled id it resolves to.
    Respell,
    /// The entity moved or was replaced: rewrite `id` and shift `pos` by the
    /// displacement the published ledger row carries.
    RebindWithDisplacement,
    /// No replacement exists; the op is dropped and reported, never guessed.
    Reject,
}

impl SaveRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Respell => "respell",
            Self::RebindWithDisplacement => "rebind_with_displacement",
            Self::Reject => "reject",
        }
    }
}

/// One row of the W4 saved-id migration table.
///
/// Every retired, aliased or moved id W1's compiled ledger publishes has an
/// explicit disposition here, plus the rule the editor applies on the next
/// save. The table is data only; the displacement itself is read from the
/// compiled fixture, never typed twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedIdMigration {
    /// Id a v0.2.4/v0.2.5 patch may still carry.
    pub legacy_id: &'static str,
    /// `moved` / `retired` / `alias` as the compiled ledger spells it.
    pub disposition: &'static str,
    /// Compiled id the op is rebound to.
    pub replacement: &'static str,
    /// What the save path does with the op.
    pub save_rule: SaveRule,
    /// Why the ledger retired or moved it.
    pub reason: &'static str,
}

/// Four ids: two moved lots, one retired parking bay, one aliased tram stop.
pub const SAVED_ID_MIGRATIONS: [SavedIdMigration; 4] = [
    SavedIdMigration {
        legacy_id: "lot:-2:-1:0",
        disposition: "moved",
        replacement: "v023/lot/-2,-1/0",
        save_rule: SaveRule::Respell,
        reason: "frontage edge re-cut against the revised Des Voeux centreline",
    },
    SavedIdMigration {
        legacy_id: "lot:-2:-1:1",
        disposition: "moved",
        replacement: "v023/lot/-2,-1/1",
        save_rule: SaveRule::Respell,
        reason: "frontage edge re-cut against the revised Des Voeux centreline",
    },
    SavedIdMigration {
        legacy_id: "car:slot_0028",
        disposition: "retired",
        replacement: "v024/slot/des_voeux_bay_0",
        save_rule: SaveRule::Reject,
        reason: "kerb realigned for the revised Des Voeux corridor; the bay is replaced by a published lay-by the editor does not regenerate",
    },
    SavedIdMigration {
        legacy_id: "city_sheung_wan_market",
        disposition: "alias",
        replacement: "v024/stop/sheung_wan_market_junction",
        save_rule: SaveRule::Respell,
        reason: "the stop moves onto the published junction lane so traffic and police route by the compiled graph",
    },
];

/// The migration row for a saved id, if the ledger retired or moved it.
pub fn saved_id_migration(id: &str) -> Option<&'static SavedIdMigration> {
    SAVED_ID_MIGRATIONS.iter().find(|row| row.legacy_id == id)
}

/// Compiles the v0.2.4 editor spelling into the W1 ledger spelling.
///
/// `lot:<cx>:<cz>:<n>` becomes `v023/lot/<cx>,<cz>/<n>` and `car:slot_NNNN`
/// becomes `v023/parked/NNN`. Ids that are already compiled (`v023/…`,
/// `v024/…`, `v026/…`) and placed ids keep their spelling. Returns `None` for
/// a legacy id that cannot be parsed; the caller reports it instead of guessing.
pub fn compiled_saved_id(id: &str) -> Option<String> {
    if let Some(rest) = id.strip_prefix("lot:") {
        let mut parts = rest.split(':');
        let cx = parts.next()?.parse::<i16>().ok()?;
        let cz = parts.next()?.parse::<i16>().ok()?;
        let index = parts.next()?.parse::<u32>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        return Some(format!("v023/lot/{cx},{cz}/{index}"));
    }
    if let Some(slot) = id.strip_prefix("car:slot_") {
        let index = slot.parse::<u32>().ok()?;
        return Some(format!("v023/parked/{index:03}"));
    }
    Some(id.to_string())
}

/// One rewritten op, kept for the HUD and the save-migration evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigratedOp {
    pub from: String,
    pub to: String,
    pub rule: SaveRule,
    pub disposition: &'static str,
}

/// Outcome of applying [`SAVED_ID_MIGRATIONS`] to a loaded patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveMigrationReport {
    pub migrated: Vec<MigratedOp>,
    /// Ops whose id resolves to nothing; the whole patch is refused.
    pub rejected: Vec<String>,
}

impl SaveMigrationReport {
    pub fn is_clean(&self) -> bool {
        self.rejected.is_empty()
    }

    /// One-line HUD summary.
    pub fn summary(&self) -> String {
        format!(
            "id migration: {} rewritten, {} rejected",
            self.migrated.len(),
            self.rejected.len()
        )
    }
}

/// The IDs a patch may target, plus the revision it was authored against.
#[derive(Clone, Debug, Default)]
pub struct LayoutTargets {
    /// Revision of the compiled base layout the patch expects.
    pub revision: String,
    /// Every entity ID that exists in that base layout.
    pub ids: BTreeSet<String>,
}

impl LayoutTargets {
    /// Builds a target index from a revision and its entity IDs.
    pub fn new(
        revision: impl Into<String>,
        ids: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            revision: revision.into(),
            ids: ids.into_iter().map(Into::into).collect(),
        }
    }
}

/// Why a patch was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverrideError {
    /// `schema_version` is not [`SCHEMA_VERSION`].
    UnknownSchemaVersion { found: u32 },
    /// The patch was authored against a different compiled layout.
    BaseRevisionMismatch { expected: String, found: String },
    /// Two records claim the same entity ID.
    DuplicateId { id: String },
    /// A record has an empty ID.
    EmptyId,
    /// A `move` / `rotate` / `scale` / `delete` names an entity that is absent.
    UnknownTarget { id: String, target: String },
    /// The `(op, kind)` pair needs a member that is absent.
    MissingField { id: String, field: &'static str },
    /// NaN or an infinity reached the document.
    NonFinite { id: String, field: &'static str },
    /// A length, radius or scale component is zero or negative.
    NonPositive { id: String, field: &'static str },
    /// A roadway has fewer than two centreline points.
    DegenerateRoadway { id: String },
}

impl fmt::Display for OverrideError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSchemaVersion { found } => {
                write!(
                    f,
                    "unknown schema_version {found}, expected {SCHEMA_VERSION}"
                )
            }
            Self::BaseRevisionMismatch { expected, found } => write!(
                f,
                "base_layout_revision '{found}' does not match the compiled layout '{expected}'"
            ),
            Self::DuplicateId { id } => write!(f, "duplicate id '{id}'"),
            Self::EmptyId => write!(f, "empty id"),
            Self::UnknownTarget { id, target } => {
                write!(f, "unknown target '{target}' for id '{id}'")
            }
            Self::MissingField { id, field } => {
                write!(f, "{id}: missing required member '{field}'")
            }
            Self::NonFinite { id, field } => {
                write!(f, "{id}: '{field}' must be finite")
            }
            Self::NonPositive { id, field } => {
                write!(f, "{id}: '{field}' must be positive")
            }
            Self::DegenerateRoadway { id } => {
                write!(f, "{id}: roadway needs at least two points")
            }
        }
    }
}

/// `editor_overrides.json` v1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorOverrides {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Tool that wrote the file.
    pub generated_by: String,
    /// Compiled layout revision the patch applies to.
    pub base_layout_revision: String,
    /// One resolved edit per entity ID.
    pub ops: Vec<EditOp>,
}

impl EditorOverrides {
    /// Empty patch against `base_layout_revision`.
    pub fn new(base_layout_revision: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            generated_by: GENERATED_BY.to_string(),
            base_layout_revision: base_layout_revision.into(),
            ops: Vec::new(),
        }
    }

    /// Parses a document. Unknown `op` / `kind` / member names fail here.
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// Reads and parses `path`.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("{} is unreadable: {err}", path.display()))?;
        Self::parse(&text).map_err(|err| format!("{} is not schema v1: {err}", path.display()))
    }

    /// Canonical text: sorted ops, `1e-4` values, two-space indentation.
    pub fn to_canonical_json(&self) -> String {
        let mut sorted = self.clone();
        sorted.ops.sort_by(|a, b| a.id.cmp(&b.id));
        let mut text = serde_json::to_string_pretty(&sorted).expect("override document serializes");
        text.push('\n');
        text
    }

    /// Upserts the final absolute edit for `op.id`, keeping IDs sorted.
    pub fn upsert(&mut self, op: EditOp) {
        match self.ops.iter_mut().find(|existing| existing.id == op.id) {
            Some(existing) => *existing = op,
            None => self.ops.push(op),
        }
        self.ops.sort_by(|a, b| a.id.cmp(&b.id));
    }

    /// The resolved edit for `id`, if any.
    pub fn op(&self, id: &str) -> Option<&EditOp> {
        self.ops.iter().find(|op| op.id == id)
    }

    /// Rejects an invalid patch with every reason and ID it can name.
    pub fn validate(&self, base: &LayoutTargets) -> Result<(), Vec<OverrideError>> {
        let mut errors = Vec::new();
        if self.schema_version != SCHEMA_VERSION {
            errors.push(OverrideError::UnknownSchemaVersion {
                found: self.schema_version,
            });
        }
        if self.base_layout_revision != base.revision {
            errors.push(OverrideError::BaseRevisionMismatch {
                expected: base.revision.clone(),
                found: self.base_layout_revision.clone(),
            });
        }
        let mut seen = BTreeSet::new();
        for op in &self.ops {
            if op.id.is_empty() {
                errors.push(OverrideError::EmptyId);
            }
            if !seen.insert(op.id.as_str()) {
                errors.push(OverrideError::DuplicateId { id: op.id.clone() });
            }
            if op.op != EditVerb::Place && op.op != EditVerb::Delete && !base.ids.contains(&op.id) {
                errors.push(OverrideError::UnknownTarget {
                    id: op.id.clone(),
                    target: op.id.clone(),
                });
            }
            if let Some(target) = &op.target {
                if !base.ids.contains(target) {
                    errors.push(OverrideError::UnknownTarget {
                        id: op.id.clone(),
                        target: target.clone(),
                    });
                }
            }
            op.validate_payload(&mut errors);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Writes `text` to `path` through a temporary file and an atomic rename,
/// keeping the previous contents as `<path>.bak`.
///
/// An installed build may sit on a read-only bundle; the caller surfaces the
/// error instead of silently dropping the edit.
pub fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, text)
        .map_err(|err| format!("{} is not writable: {err}", temp.display()))?;
    if path.exists() {
        let backup = path.with_extension("json.bak");
        std::fs::copy(path, &backup)
            .map_err(|err| format!("{} recovery copy failed: {err}", backup.display()))?;
    }
    std::fs::rename(&temp, path).map_err(|err| {
        let _ = std::fs::remove_file(&temp);
        format!("{} atomic replace failed: {err}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plan's example, plus the document members v1 requires.
    const CANONICAL: &str = r#"{
  "schema_version": 1,
  "generated_by": "GTCSA in-game editor (--editor)",
  "base_layout_revision": "hk_downtown_2024_11_30",
  "ops": [
    {
      "id": "bldg_0001",
      "op": "place",
      "kind": "building",
      "archetype": "tong_lau_shophouse",
      "district": "sheung_wan",
      "pos": [
        12.5,
        0.036,
        -40.0
      ],
      "yaw_rad": 1.5708,
      "scale": [
        1.0,
        1.0,
        1.0
      ]
    },
    {
      "id": "car_0001",
      "op": "place",
      "kind": "parked_car",
      "archetype": "cyber_coupe",
      "pos": [
        6.8,
        0.036,
        20.0
      ],
      "yaw_rad": 0.0
    },
    {
      "id": "coh_0001",
      "op": "place",
      "kind": "cohort_anchor",
      "cohort": "dragons",
      "pos": [
        30.0,
        0.036,
        -8.0
      ],
      "yaw_rad": 3.14,
      "radius_m": 18.0
    },
    {
      "id": "road_0001",
      "op": "place",
      "kind": "roadway",
      "class": "side_street",
      "points": [
        [
          0.0,
          0.036,
          -20.0
        ],
        [
          0.0,
          0.036,
          20.0
        ]
      ]
    },
    {
      "id": "walk_0001",
      "op": "place",
      "kind": "walkway",
      "pos": [
        0.0,
        6.2,
        0.0
      ],
      "yaw_rad": 0.0,
      "length_m": 24.0,
      "width_m": 2.4
    }
  ]
}
"#;

    const REVISION: &str = "hk_downtown_2024_11_30";

    fn base() -> LayoutTargets {
        LayoutTargets::new(
            REVISION,
            [
                "road_0001",
                "bldg_0001",
                "walk_0001",
                "car_0001",
                "coh_0001",
            ],
        )
    }

    #[test]
    fn canonical_schema_round_trips() {
        let doc = EditorOverrides::parse(CANONICAL).expect("canonical example parses");
        doc.validate(&base()).expect("canonical example is valid");
        assert_eq!(doc.to_canonical_json(), CANONICAL);
        let reparsed = EditorOverrides::parse(&doc.to_canonical_json()).expect("round trip parses");
        assert_eq!(reparsed, doc);
        assert_eq!(reparsed.to_canonical_json(), CANONICAL);
    }

    #[test]
    fn ops_are_sorted_and_values_are_canonicalized() {
        let messy = r#"{
          "schema_version": 1,
          "generated_by": "hand edit",
          "base_layout_revision": "hk_downtown_2024_11_30",
          "ops": [
            {"id": "walk_0001", "op": "place", "kind": "walkway",
             "pos": [0.0, 6.20004, -0.0], "yaw_rad": 0.0,
             "length_m": 24.000049, "width_m": 2.4},
            {"id": "car_0001", "op": "place", "kind": "parked_car",
             "archetype": "cyber_coupe", "pos": [6.8, 0.036, 20.0], "yaw_rad": 0.0}
          ]
        }"#;
        let doc = EditorOverrides::parse(messy).expect("messy document parses");
        doc.validate(&base()).expect("messy document is valid");
        let canonical = doc.to_canonical_json();
        let ids: Vec<&str> = doc.ops.iter().map(|op| op.id.as_str()).collect();
        assert_eq!(ids, ["walk_0001", "car_0001"], "storage order is untouched");
        let walk = doc.op("walk_0001").expect("walk op");
        assert_eq!(walk.pos.unwrap()[1].get(), 6.2, "1e-4 precision");
        assert_eq!(walk.length_m.unwrap().get(), 24.0, "midpoint rounds down");
        assert!(
            canonical.contains("[\n        0.0,\n        6.2,\n        0.0\n      ]"),
            "1e-4 rounding and negative zero: {canonical}"
        );
        assert!(
            !canonical.contains("6.20004") && !canonical.contains("24.000049"),
            "no sub-1e-4 digits survive: {canonical}"
        );
        let sorted = EditorOverrides::parse(&canonical).expect("canonical text parses");
        let ids: Vec<&str> = sorted.ops.iter().map(|op| op.id.as_str()).collect();
        assert_eq!(
            ids,
            ["car_0001", "walk_0001"],
            "canonical text is id-sorted"
        );
    }

    #[test]
    fn delete_writes_a_tombstone_without_payload() {
        let mut doc = EditorOverrides::parse(CANONICAL).expect("parse");
        doc.upsert(EditOp::delete("bldg_0001", EntityKind::Building));
        doc.validate(&base())
            .expect("tombstone over a live ID is valid");
        assert_eq!(doc.op("bldg_0001").unwrap().op, EditVerb::Delete);
        assert_eq!(
            doc.ops.iter().filter(|op| op.id == "bldg_0001").count(),
            1,
            "upsert keeps one resolved edit per ID"
        );
        let canonical = doc.to_canonical_json();
        assert!(canonical.contains("\"op\": \"delete\""), "{canonical}");
        assert!(!canonical.contains("tong_lau_shophouse"), "{canonical}");
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let mut doc = EditorOverrides::parse(CANONICAL).expect("parse");
        doc.ops.push(doc.ops[0].clone());
        let errors = doc.validate(&base()).expect_err("duplicate id");
        assert!(
            errors
                .iter()
                .any(|err| matches!(err, OverrideError::DuplicateId { id } if id == "bldg_0001")),
            "{errors:?}"
        );
    }

    #[test]
    fn wrong_base_revision_is_rejected() {
        let mut doc = EditorOverrides::parse(CANONICAL).expect("parse");
        doc.base_layout_revision = "hk_downtown_2024_12_01".to_string();
        let errors = doc.validate(&base()).expect_err("revision drift");
        assert!(
            errors.iter().any(|err| matches!(
                err,
                OverrideError::BaseRevisionMismatch { found, .. } if found == "hk_downtown_2024_12_01"
            )),
            "{errors:?}"
        );
    }

    #[test]
    fn unknown_targets_and_revisions_are_rejected() {
        let mut doc = EditorOverrides::parse(CANONICAL).expect("parse");
        let mut ghost = EditOp::delete("bldg_9999", EntityKind::Building);
        ghost.op = EditVerb::Move;
        ghost.pos = Some([
            Quantized::new(1.0),
            Quantized::new(0.0),
            Quantized::new(1.0),
        ]);
        doc.upsert(ghost);
        let errors = doc.validate(&base()).expect_err("unknown target");
        assert!(
            errors.iter().any(|err| matches!(
                err,
                OverrideError::UnknownTarget { target, .. } if target == "bldg_9999"
            )),
            "{errors:?}"
        );

        let mut doc = EditorOverrides::parse(CANONICAL).expect("parse");
        doc.schema_version = 2;
        let errors = doc.validate(&base()).expect_err("schema drift");
        assert!(
            errors
                .iter()
                .any(|err| matches!(err, OverrideError::UnknownSchemaVersion { found: 2 })),
            "{errors:?}"
        );
    }

    #[test]
    fn unknown_kinds_ops_and_members_are_rejected_by_the_parser() {
        for (needle, replacement) in [
            ("\"kind\": \"building\"", "\"kind\": \"skyscraper\""),
            ("\"op\": \"place\"", "\"op\": \"paint\""),
            ("\"yaw_rad\": 1.5708", "\"yaw_degrees\": 90.0"),
        ] {
            let broken = CANONICAL.replace(needle, replacement);
            assert!(broken.contains(replacement), "fixture must change");
            assert!(
                EditorOverrides::parse(&broken).is_err(),
                "{replacement} must be rejected"
            );
        }
    }

    #[test]
    fn nan_nonpositive_scale_and_missing_members_are_rejected() {
        let mut doc = EditorOverrides::parse(CANONICAL).expect("parse");
        let mut op = doc.op("bldg_0001").unwrap().clone();
        op.pos = Some([
            Quantized::new(f64::NAN),
            Quantized::new(0.0),
            Quantized::new(0.0),
        ]);
        op.scale = Some([
            Quantized::new(0.0),
            Quantized::new(1.0),
            Quantized::new(1.0),
        ]);
        op.yaw_rad = None;
        doc.upsert(op);
        let errors = doc.validate(&base()).expect_err("invalid building op");
        assert!(
            errors.iter().any(|err| matches!(
                err,
                OverrideError::NonFinite { id, field } if id == "bldg_0001" && *field == "pos"
            )),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|err| matches!(
                err,
                OverrideError::NonPositive { field, .. } if *field == "scale"
            )),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|err| matches!(
                err,
                OverrideError::MissingField { field, .. } if *field == "yaw_rad"
            )),
            "{errors:?}"
        );
    }

    #[test]
    fn degenerate_roadway_is_rejected() {
        let mut doc = EditorOverrides::new(REVISION);
        let mut op = EditOp::delete("road_0001", EntityKind::Roadway);
        op.op = EditVerb::Place;
        op.class = Some(RoadClass::SideStreet);
        op.points = Some(vec![[
            Quantized::new(0.0),
            Quantized::new(0.0),
            Quantized::new(0.0),
        ]]);
        doc.upsert(op);
        let errors = doc.validate(&base()).expect_err("one-point roadway");
        assert!(
            errors.iter().any(
                |err| matches!(err, OverrideError::DegenerateRoadway { id } if id == "road_0001")
            ),
            "{errors:?}"
        );
    }

    #[test]
    fn district_and_road_class_share_the_metamap_taxonomy() {
        assert_eq!(
            serde_json::to_string(&DistrictId::SheungWan).unwrap(),
            "\"sheung_wan\""
        );
        assert_eq!(
            serde_json::to_string(&RoadClass::SideStreet).unwrap(),
            "\"side_street\""
        );
    }
}
