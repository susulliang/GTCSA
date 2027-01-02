//! v0.3.1 WS-P1C: deterministic ground/wall decal placement for the Chongqing CBD.
//!
//! Produces the `Vec<DecalInstance>` uploaded to [`engine_render::decal::DecalPass`].
//! Every decal is placed from committed data, never at random at runtime:
//!
//! * **Hero plaza** — the Jiefangbei square footprint from
//!   [`geography_cq::plaza_rect_m`] at [`geography_cq::plaza_walk_y`], filled on
//!   a hashed 3.8 m grid (cracks, grime, oil, manholes, ground flyers, stencil
//!   graffiti; storefront-rim cells bias toward posters/stains). Decals are
//!   lifted 0.022–0.038 m above the deck.
//! * **Street document** — [`super::cq_street_document`] ground sections
//!   (`layer == 0`): oil patches, tire marks, road-paint arrows/慢/停, yellow
//!   dashes, zebra fragments and manholes on carriageways; grime, cracks,
//!   manholes, flyers and graffiti along kerbs and pavements. Station/lateral
//!   cells are hashed with the section id so output is stable across runs and
//!   platforms, and a length-proportional per-section quota keeps the total
//!   inside the frame budget.
//! * **Shopfronts** — authored frontage intervals: vertical sign decals and
//!   posters on the shopfront line plus a threshold stain/flyer on the pavement.
//! * **Landmarks** — [`geography_cq::CQ_LANDMARKS`] anchors inside the plaza
//!   get a small deterministic ring of storytelling decals around the monument.
//!
//! All atlas cells come from `tools/fixtures/decal_atlas.json` (embedded with
//! `include_str!`); `atlas_rect` is derived from the cell coordinate with the
//! contract's `u = (col + u_local) / 8, v = (row + v_local) / 8` rule.

use std::sync::OnceLock;

use engine_render::DecalInstance;
use glam::{Vec2, Vec3};
use serde::Deserialize;

use super::cq_roads;
use super::cq_street_contract::{Access, Oneway, Section, Side, StreetDocument};
use super::geography_cq;

/// Embedded decal atlas manifest written by `tools/build_decal_atlas.py`.
const DECAL_MANIFEST_JSON: &str = include_str!("../../../../tools/fixtures/decal_atlas.json");

/// Atlas grid edge length (cells per side) from the Wave-0 decal contract.
pub const ATLAS_GRID: u32 = 8;
/// Atlas cell size in UV units (`1 / 8`).
pub const ATLAS_CELL_UV: f32 = 1.0 / ATLAS_GRID as f32;

/// Hard cap on the number of placed decals (frame budget, inside 2000–4000).
pub const MAX_GROUND_DECALS: usize = 3400;
/// Hashed plaza grid pitch in metres.
pub const PLAZA_CELL_M: f32 = 3.8;
/// Minimum lift above the deck (m).
pub const DECAL_LIFT_MIN_M: f32 = 0.022;
/// Lift step per hash slot (m); four slots span 0.022..0.038 m.
pub const DECAL_LIFT_STEP_M: f32 = 0.004;
/// Station pitch along carriageways (m).
pub const ROAD_STATION_STEP_M: f32 = 5.0;
/// Station pitch along foot ways (m).
pub const FOOT_STATION_STEP_M: f32 = 4.0;

/// Decal categories defined by the v0.3.1 decal atlas contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecalCategory {
    Poster,
    Sign,
    Stain,
    Oil,
    Tire,
    Crack,
    RoadPaint,
    Manhole,
    Graffiti,
}

impl DecalCategory {
    pub const COUNT: usize = 9;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Poster,
        Self::Sign,
        Self::Stain,
        Self::Oil,
        Self::Tire,
        Self::Crack,
        Self::RoadPaint,
        Self::Manhole,
        Self::Graffiti,
    ];

    /// Parses the contract category id (`road_paint`, `sign`, ...).
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "poster" => Some(Self::Poster),
            "sign" => Some(Self::Sign),
            "stain" => Some(Self::Stain),
            "oil" => Some(Self::Oil),
            "tire" => Some(Self::Tire),
            "crack" => Some(Self::Crack),
            "road_paint" => Some(Self::RoadPaint),
            "manhole" => Some(Self::Manhole),
            "graffiti" => Some(Self::Graffiti),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Poster => "poster",
            Self::Sign => "sign",
            Self::Stain => "stain",
            Self::Oil => "oil",
            Self::Tire => "tire",
            Self::Crack => "crack",
            Self::RoadPaint => "road_paint",
            Self::Manhole => "manhole",
            Self::Graffiti => "graffiti",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Poster => 0,
            Self::Sign => 1,
            Self::Stain => 2,
            Self::Oil => 3,
            Self::Tire => 4,
            Self::Crack => 5,
            Self::RoadPaint => 6,
            Self::Manhole => 7,
            Self::Graffiti => 8,
        }
    }
}

/// One resolved atlas cell from the embedded manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct AtlasCell {
    pub name: String,
    pub category: DecalCategory,
    pub cell: [u32; 2],
    pub rect: [f32; 4],
    pub world_size_m: f32,
    pub opacity: f32,
    pub roughness: f32,
}

#[derive(Deserialize)]
struct ManifestCell {
    name: String,
    cell: [u32; 2],
    world_size_m: f32,
    opacity: f32,
    roughness: f32,
    category: String,
}

#[derive(Deserialize)]
struct DecalManifest {
    cells: Vec<ManifestCell>,
}

/// Parsed, category-indexed decal atlas catalog.
#[derive(Clone, Debug)]
pub struct DecalCatalog {
    cells: Vec<AtlasCell>,
    by_category: [Vec<usize>; DecalCategory::COUNT],
}

impl DecalCatalog {
    /// Parses the manifest JSON (contract fields `name`, `cell`, `world_size_m`,
    /// `opacity`, `roughness`, `category`) into the catalog.
    pub fn from_manifest_json(text: &str) -> Result<Self, String> {
        let manifest: DecalManifest =
            serde_json::from_str(text).map_err(|error| format!("decal manifest: {error}"))?;
        let mut cells = Vec::with_capacity(manifest.cells.len());
        let mut by_category: [Vec<usize>; DecalCategory::COUNT] =
            std::array::from_fn(|_| Vec::new());
        for (index, raw) in manifest.cells.iter().enumerate() {
            let category = DecalCategory::parse(&raw.category).ok_or_else(|| {
                format!("decal cell {}: unknown category {}", raw.name, raw.category)
            })?;
            let [col, row] = raw.cell;
            if col >= ATLAS_GRID || row >= ATLAS_GRID {
                return Err(format!(
                    "decal cell {}: cell [{col}, {row}] outside {ATLAS_GRID}x{ATLAS_GRID}",
                    raw.name
                ));
            }
            if !raw.world_size_m.is_finite() || raw.world_size_m <= 0.0 {
                return Err(format!("decal cell {}: invalid world_size_m", raw.name));
            }
            let rect = cell_rect(col, row);
            cells.push(AtlasCell {
                name: raw.name.clone(),
                category,
                cell: [col, row],
                rect,
                world_size_m: raw.world_size_m,
                opacity: raw.opacity.clamp(0.0, 1.0),
                roughness: raw.roughness.clamp(0.0, 1.0),
            });
            by_category[category.index()].push(index);
        }
        Ok(Self { cells, by_category })
    }

    /// Process-wide catalog parsed once from the embedded manifest.
    pub fn global() -> &'static Self {
        static CATALOG: OnceLock<DecalCatalog> = OnceLock::new();
        CATALOG.get_or_init(|| {
            Self::from_manifest_json(DECAL_MANIFEST_JSON)
                .expect("embedded decal_atlas.json must stay schema-valid")
        })
    }

    pub fn cells(&self) -> &[AtlasCell] {
        &self.cells
    }

    /// All cells of one category, in manifest order.
    pub fn category_cells(&self, category: DecalCategory) -> impl Iterator<Item = &AtlasCell> {
        self.by_category[category.index()]
            .iter()
            .map(|&index| &self.cells[index])
    }

    /// Deterministically picks a cell of `category` using `hash`.
    pub fn pick(&self, category: DecalCategory, hash: u32) -> Option<&AtlasCell> {
        let list = &self.by_category[category.index()];
        if list.is_empty() {
            return None;
        }
        let index = list[(hash as usize) % list.len()];
        Some(&self.cells[index])
    }

    /// Deterministically picks a cell of `category` whose name starts with
    /// `prefix` (e.g. `"road_arrow"`), falling back to any cell of the category.
    pub fn pick_named(
        &self,
        category: DecalCategory,
        prefix: &str,
        hash: u32,
    ) -> Option<&AtlasCell> {
        let matches: Vec<&AtlasCell> = self
            .category_cells(category)
            .filter(|cell| cell.name.starts_with(prefix))
            .collect();
        if matches.is_empty() {
            return self.pick(category, hash);
        }
        Some(matches[(hash as usize) % matches.len()])
    }

    /// Category of the cell whose atlas rect equals `rect`.
    pub fn category_of_rect(&self, rect: [f32; 4]) -> Option<DecalCategory> {
        self.cells
            .iter()
            .find(|cell| {
                cell.rect
                    .iter()
                    .zip(rect.iter())
                    .all(|(a, b)| (a - b).abs() < 1e-5)
            })
            .map(|cell| cell.category)
    }
}

/// Atlas UV rect `[u0, v0, du, dv]` for grid cell `(col, row)`.
pub fn cell_rect(col: u32, row: u32) -> [f32; 4] {
    [
        col as f32 * ATLAS_CELL_UV,
        row as f32 * ATLAS_CELL_UV,
        ATLAS_CELL_UV,
        ATLAS_CELL_UV,
    ]
}

/// Placement census for logs, tests and the evidence report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecalStats {
    pub total: usize,
    pub by_category: [usize; DecalCategory::COUNT],
    /// Flat decals inside the hero plaza footprint.
    pub plaza: usize,
    /// Flat decals on street decks / pavements outside the plaza.
    pub street: usize,
    /// Vertical decals on the shopfront line.
    pub wall: usize,
}

impl DecalStats {
    pub fn summary(&self) -> String {
        let cats = DecalCategory::ALL
            .iter()
            .map(|c| format!("{}={}", c.as_str(), self.by_category[c.index()]))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "cq decals total={} plaza={} street={} wall={} | {cats}",
            self.total, self.plaza, self.street, self.wall
        )
    }
}

// ---------------------------------------------------------------------------
// Deterministic hashing
// ---------------------------------------------------------------------------

fn ihash(a: u32, b: u32, c: u32) -> u32 {
    let mut h = a
        .wrapping_mul(374761393)
        .wrapping_add(b.wrapping_mul(668265263))
        .wrapping_add(c.wrapping_mul(1442695041));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

fn hash01(a: u32, b: u32, c: u32) -> f32 {
    (ihash(a, b, c) >> 8) as f32 / 16_777_216.0
}

fn fnv1a(text: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in text.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

fn lift_for(a: u32, b: u32, c: u32) -> f32 {
    DECAL_LIFT_MIN_M + (ihash(a, b, c) % 5) as f32 * DECAL_LIFT_STEP_M
}

// ---------------------------------------------------------------------------
// Instance construction
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn make_instance(
    cell: &AtlasCell,
    pos: Vec3,
    normal: Vec3,
    tangent: Vec3,
    size: [f32; 2],
    rotation: f32,
    opacity_scale: f32,
) -> DecalInstance {
    DecalInstance {
        pos: pos.to_array(),
        normal: normal.to_array(),
        tangent: tangent.to_array(),
        size,
        atlas_rect: cell.rect,
        rotation,
        opacity: (cell.opacity * opacity_scale).clamp(0.0, 1.0),
        roughness: cell.roughness,
    }
    .sanitized()
}

fn scaled_size(cell: &AtlasCell, scale: f32) -> [f32; 2] {
    let s = cell.world_size_m * scale;
    [s, s]
}

fn random_rotation(a: u32, b: u32, c: u32) -> f32 {
    hash01(a, b, c) * std::f32::consts::TAU
}

// ---------------------------------------------------------------------------
// Placement
// ---------------------------------------------------------------------------

/// Builds the full deterministic Chongqing CBD decal list (uncached).
pub fn build_ground_decals() -> Vec<DecalInstance> {
    let catalog = DecalCatalog::global();
    let mut out = Vec::with_capacity(MAX_GROUND_DECALS);
    place_plaza(&mut out, catalog);
    place_frontages(&mut out, catalog);
    place_landmarks(&mut out, catalog);
    let remaining = MAX_GROUND_DECALS.saturating_sub(out.len());
    if let Some(document) = super::cq_street_document() {
        place_streets(&mut out, catalog, document, remaining);
    }
    out.truncate(MAX_GROUND_DECALS);
    out
}

/// Cached placement list (built once, cloned per call).
pub fn ground_decals() -> Vec<DecalInstance> {
    static DECALS: OnceLock<Vec<DecalInstance>> = OnceLock::new();
    DECALS.get_or_init(build_ground_decals).clone()
}

/// Census of the cached placement list.
pub fn ground_decal_stats() -> DecalStats {
    let catalog = DecalCatalog::global();
    let decals = ground_decals();
    let (px0, px1, pz0, pz1) = geography_cq::plaza_rect_m();
    let mut stats = DecalStats {
        total: decals.len(),
        ..DecalStats::default()
    };
    for decal in &decals {
        if let Some(category) = catalog.category_of_rect(decal.atlas_rect) {
            stats.by_category[category.index()] += 1;
        }
        if decal.normal[1].abs() < 0.5 {
            stats.wall += 1;
        } else if decal.pos[0] >= px0
            && decal.pos[0] <= px1
            && decal.pos[2] >= pz0
            && decal.pos[2] <= pz1
        {
            stats.plaza += 1;
        } else {
            stats.street += 1;
        }
    }
    stats
}

/// Hero plaza: hashed 3.8 m grid over the Jiefangbei square footprint.
fn place_plaza(out: &mut Vec<DecalInstance>, catalog: &DecalCatalog) {
    let (x0, x1, z0, z1) = geography_cq::plaza_rect_m();
    let deck = geography_cq::plaza_walk_y();
    let inset = 2.4;
    let nx = ((x1 - x0 - 2.0 * inset) / PLAZA_CELL_M).floor().max(1.0) as i32;
    let nz = ((z1 - z0 - 2.0 * inset) / PLAZA_CELL_M).floor().max(1.0) as i32;
    let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);

    for cz in 0..nz {
        for cx in 0..nx {
            let (ucx, ucz) = (cx as u32, cz as u32);
            // ~84 % of cells carry a decal: keeps the plaza dense without
            // reading as a uniform stamp grid.
            if ihash(ucx, ucz, 303) % 100 >= 84 {
                continue;
            }
            let x = x0 + inset + (cx as f32 + 0.15 + 0.7 * hash01(ucx, ucz, 101)) * PLAZA_CELL_M;
            let z = z0 + inset + (cz as f32 + 0.15 + 0.7 * hash01(ucx, ucz, 202)) * PLAZA_CELL_M;
            // Keep the monument base ring clear.
            if Vec2::new(x, z).distance(monument) < 5.5 {
                continue;
            }
            let edge = -geography_cq::plaza_outside_m(x, z);
            let near_edge = edge < 5.0;
            let roll = (ihash(ucx, ucz, 404) % 1000) as f32 / 1000.0;
            let rot = random_rotation(ucx, ucz, 707);
            let (category, scale, rotation, opacity_scale) = if near_edge {
                if roll < 0.22 {
                    (DecalCategory::Poster, 0.62, rot, 0.95)
                } else if roll < 0.44 {
                    (DecalCategory::Stain, 0.9, rot, 1.0)
                } else if roll < 0.64 {
                    (DecalCategory::Crack, 1.0, rot, 1.0)
                } else if roll < 0.74 {
                    (DecalCategory::Graffiti, 0.85, rot, 0.9)
                } else if roll < 0.82 {
                    (DecalCategory::Manhole, 1.0, 0.0, 1.0)
                } else if roll < 0.90 {
                    (DecalCategory::Oil, 0.75, rot, 1.0)
                } else {
                    (DecalCategory::Stain, 0.8, rot, 0.95)
                }
            } else if roll < 0.32 {
                (DecalCategory::Crack, 1.0, rot, 1.0)
            } else if roll < 0.60 {
                (DecalCategory::Stain, 1.0, rot, 1.0)
            } else if roll < 0.72 {
                (DecalCategory::Oil, 0.85, rot, 1.0)
            } else if roll < 0.80 {
                (DecalCategory::Manhole, 1.0, 0.0, 1.0)
            } else if roll < 0.90 {
                (DecalCategory::Crack, 0.8, rot, 0.95)
            } else {
                (DecalCategory::Stain, 0.8, rot, 0.95)
            };
            let Some(cell) = catalog.pick(category, ihash(ucx, ucz, 505)) else {
                continue;
            };
            let lift = lift_for(ucx, ucz, 606);
            out.push(make_instance(
                cell,
                Vec3::new(x, deck + lift, z),
                Vec3::Y,
                Vec3::X,
                scaled_size(cell, scale),
                rotation,
                opacity_scale,
            ));
        }
    }
}

/// Shopfronts: vertical sign + poster on the facade line and a threshold stain.
fn place_frontages(out: &mut Vec<DecalInstance>, catalog: &DecalCatalog) {
    let Some(document) = super::cq_street_document() else {
        return;
    };
    let tuning = cq_roads::RoadTuning::default();
    for (index, frontage) in document.frontages.iter().enumerate() {
        if frontage.is_empty() {
            continue;
        }
        let Some(section) = document.section(&frontage.section_id) else {
            continue;
        };
        if section.layer != 0 {
            continue;
        }
        let mid = (frontage.s0_m + frontage.s1_m) * 0.5;
        let Ok(sample) = section.sample(section.station0_m + mid) else {
            continue;
        };
        let fi = index as u32;
        let side_sign = match frontage.side {
            Side::Left => -1.0,
            Side::Right => 1.0,
        };
        let side = Vec3::from_array(sample.side) * side_sign;
        let tangent = Vec3::from_array(sample.tangent);
        let corridor_half = cq_roads::corridor_half_m(section, &tuning);
        let base = Vec3::from_array(sample.xyz);
        let wall_x = base.x + side.x * corridor_half;
        let wall_z = base.z + side.z * corridor_half;
        let door_y = frontage.door_y_m;
        let wall_normal = -side;

        // Sign above the door (vertical decal on the shopfront line).
        if let Some(cell) = catalog.pick(DecalCategory::Sign, ihash(fi, 1, 31)) {
            out.push(make_instance(
                cell,
                Vec3::new(wall_x, door_y + 1.85, wall_z),
                wall_normal,
                tangent,
                scaled_size(cell, 0.85),
                0.0,
                1.0,
            ));
        }
        // Poster beside the door.
        if let Some(cell) = catalog.pick(DecalCategory::Poster, ihash(fi, 2, 37)) {
            let offset = 1.4;
            out.push(make_instance(
                cell,
                Vec3::new(
                    wall_x + tangent.x * offset,
                    door_y + 1.35,
                    wall_z + tangent.z * offset,
                ),
                wall_normal,
                tangent,
                scaled_size(cell, 0.72),
                0.0,
                1.0,
            ));
        }
        // Threshold grime / flyer on the pavement in front of the door.
        let threshold_lat = (corridor_half - 0.85).max(0.0);
        let tx = base.x + side.x * threshold_lat;
        let tz = base.z + side.z * threshold_lat;
        let ty = door_y + lift_for(fi, 3, 41);
        let ground_cell = if ihash(fi, 4, 43) % 3 == 0 {
            catalog.pick(DecalCategory::Poster, ihash(fi, 5, 47))
        } else {
            catalog.pick(DecalCategory::Stain, ihash(fi, 6, 53))
        };
        if let Some(cell) = ground_cell {
            let scale = if cell.category == DecalCategory::Poster {
                0.55
            } else {
                0.75
            };
            out.push(make_instance(
                cell,
                Vec3::new(tx, ty, tz),
                Vec3::Y,
                Vec3::X,
                scaled_size(cell, scale),
                random_rotation(fi, 7, 59),
                1.0,
            ));
        }
    }
}

/// Landmark accents: a deterministic ring of storytelling decals around every
/// landmark anchor that lies on the hero plaza.
fn place_landmarks(out: &mut Vec<DecalInstance>, catalog: &DecalCatalog) {
    let (x0, x1, z0, z1) = geography_cq::plaza_rect_m();
    let deck = geography_cq::plaza_walk_y();
    for (li, landmark) in geography_cq::CQ_LANDMARKS.iter().enumerate() {
        let c = landmark.center;
        if c.x < x0 || c.x > x1 || c.y < z0 || c.y > z1 {
            continue;
        }
        let lu = li as u32;
        for j in 0..12u32 {
            let angle = (j as f32 + hash01(lu, j, 1)) * std::f32::consts::TAU / 12.0;
            let radius = geography_cq::MONUMENT_PLAZA_R_M + 1.5 + hash01(lu, j, 2) * 4.5;
            let x = c.x + angle.cos() * radius;
            let z = c.y + angle.sin() * radius;
            if geography_cq::plaza_outside_m(x, z) > -2.0 {
                continue;
            }
            let category = match j % 4 {
                0 => DecalCategory::Crack,
                1 => DecalCategory::Stain,
                2 => DecalCategory::Manhole,
                _ => DecalCategory::Graffiti,
            };
            let Some(cell) = catalog.pick(category, ihash(lu, j, 3)) else {
                continue;
            };
            let lift = lift_for(lu, j, 4);
            out.push(make_instance(
                cell,
                Vec3::new(x, deck + lift, z),
                Vec3::Y,
                Vec3::X,
                scaled_size(cell, 0.9),
                if category == DecalCategory::Manhole {
                    0.0
                } else {
                    random_rotation(lu, j, 5)
                },
                1.0,
            ));
        }
    }
}

fn section_eligible(section: &Section) -> bool {
    section.layer == 0
        && section.xyz_m.len() >= 2
        && !section.access.is_empty()
        && section
            .access
            .iter()
            .any(|access| matches!(access, Access::Walk | Access::Drive))
        && section.length_m() >= 3.0
}

/// Street document: carriageway paint/oil/tire and pavement grime/cracks.
///
/// Each section gets a length-proportional quota of the remaining budget so
/// the total stays inside [`MAX_GROUND_DECALS`] while every street keeps some
/// decals; candidates inside a section are thinned evenly across its stations.
fn place_streets(
    out: &mut Vec<DecalInstance>,
    catalog: &DecalCatalog,
    document: &StreetDocument,
    budget: usize,
) {
    if budget == 0 {
        return;
    }
    let tuning = cq_roads::RoadTuning::default();
    let sections: Vec<&Section> = document
        .sections
        .iter()
        .filter(|section| section_eligible(section))
        .collect();
    let total_len: f32 = sections.iter().map(|section| section.length_m()).sum();
    if total_len <= 0.0 {
        return;
    }
    let budget_f = budget as f32;
    for section in sections {
        if out.len() >= MAX_GROUND_DECALS {
            break;
        }
        let sh = fnv1a(&section.id);
        let len = section.length_m();
        let exact = len / total_len * budget_f;
        let mut quota = exact.floor() as usize;
        if hash01(sh, 0, 991) < exact.fract() {
            quota += 1;
        }
        if quota == 0 {
            continue;
        }
        let mut local = Vec::new();
        collect_section_candidates(&mut local, catalog, section, sh, &tuning);
        if local.len() <= quota {
            out.extend(local);
        } else {
            for i in 0..quota {
                let pick = (i * local.len()) / quota;
                out.push(local[pick]);
            }
        }
    }
}

fn collect_section_candidates(
    local: &mut Vec<DecalInstance>,
    catalog: &DecalCatalog,
    section: &Section,
    sh: u32,
    tuning: &cq_roads::RoadTuning,
) {
    let length = section.length_m();
    let drive = section.access.contains(&Access::Drive);
    let width = cq_roads::carriageway_width(section);
    let half_cw = width * 0.5;
    let corridor_half = cq_roads::corridor_half_m(section, tuning);
    let step = if drive {
        ROAD_STATION_STEP_M
    } else {
        FOOT_STATION_STEP_M
    };
    let offset = hash01(sh, 1, 7) * step;
    if length <= offset + 0.5 {
        return;
    }
    let station_count = ((length - offset) / step).floor() as u32 + 1;
    let lanes = ((width / 3.5).round() as u32).clamp(1, 4);
    let oneway_forward = section.oneway == Oneway::Forward;
    let two_way = section.oneway == Oneway::TwoWay;

    for k in 0..station_count {
        let s = (offset + k as f32 * step).min(length);
        let Ok(sample) = section.sample(section.station0_m + s) else {
            continue;
        };
        let base = Vec3::from_array(sample.xyz);
        // The hero plaza pass owns everything inside the square footprint.
        if geography_cq::plaza_outside_m(base.x, base.z) < 0.0 {
            continue;
        }
        let n = Vec3::from_array(sample.normal);
        let t = Vec3::from_array(sample.tangent);
        let side = Vec3::from_array(sample.side);
        let lift = lift_for(sh, k, 13);

        let ground_point = |lateral: f32| -> Vec3 { base + side * lateral + n * lift };

        if drive {
            // --- Carriageway: lane-anchored markings and wear ---
            let lane = ihash(sh, k, 11) % lanes;
            let lane_width = width / lanes as f32;
            let lane_lat = -half_cw + (lane as f32 + 0.5) * lane_width;
            let lane_pos = ground_point(lane_lat);
            let roll = ihash(sh, k, 17) % 100;

            // Straight / turn arrows.
            if roll < 9 {
                if let Some(cell) =
                    catalog.pick_named(DecalCategory::RoadPaint, "road_arrow", ihash(sh, k, 19))
                {
                    // Image top (v = 0) maps to +binormal; rotate so the arrow
                    // points along travel. Left-hand lanes of a two-way road
                    // travel against the section tangent.
                    let against = two_way && lane_lat < 0.0;
                    let forward = oneway_forward || !against;
                    let rotation = if forward {
                        -std::f32::consts::FRAC_PI_2
                    } else {
                        std::f32::consts::FRAC_PI_2
                    };
                    local.push(make_instance(
                        cell,
                        lane_pos,
                        n,
                        t,
                        scaled_size(cell, 0.9),
                        rotation,
                        1.0,
                    ));
                }
            }
            // Road text 慢 / 停 on approach lanes.
            if ihash(sh, k, 23) % 100 < 4 {
                let prefix = if ihash(sh, k, 29) % 2 == 0 {
                    "road_text_man"
                } else {
                    "road_text_stop"
                };
                if let Some(cell) =
                    catalog.pick_named(DecalCategory::RoadPaint, prefix, ihash(sh, k, 31))
                {
                    local.push(make_instance(
                        cell,
                        lane_pos,
                        n,
                        t,
                        scaled_size(cell, 0.85),
                        std::f32::consts::PI,
                        1.0,
                    ));
                }
            }
            // Tire marks along the lane.
            if ihash(sh, k, 37) % 100 < 11 {
                if let Some(cell) = catalog.pick(DecalCategory::Tire, ihash(sh, k, 41)) {
                    let size = [cell.world_size_m, cell.world_size_m * 0.45];
                    let rotation = if ihash(sh, k, 43) % 2 == 0 {
                        0.0
                    } else {
                        std::f32::consts::PI
                    };
                    local.push(make_instance(cell, lane_pos, n, t, size, rotation, 1.0));
                }
            }
            // Oil patches on the lane.
            if ihash(sh, k, 47) % 100 < 8 {
                if let Some(cell) = catalog.pick(DecalCategory::Oil, ihash(sh, k, 53)) {
                    let size = [cell.world_size_m * 0.9, cell.world_size_m * 0.8];
                    local.push(make_instance(
                        cell,
                        lane_pos,
                        n,
                        t,
                        size,
                        random_rotation(sh, k, 59),
                        1.0,
                    ));
                }
            }
            // Manhole covers near the gutter.
            if ihash(sh, k, 61) % 100 < 4 {
                if let Some(cell) = catalog.pick(DecalCategory::Manhole, ihash(sh, k, 67)) {
                    let gutter_sign = if ihash(sh, k, 71) % 2 == 0 { -1.0 } else { 1.0 };
                    let lateral = gutter_sign * (half_cw - 0.7).max(0.2);
                    local.push(make_instance(
                        cell,
                        ground_point(lateral),
                        n,
                        t,
                        scaled_size(cell, 1.0),
                        0.0,
                        1.0,
                    ));
                }
            }
            // Yellow centre line dashes.
            if width >= 5.0 && ihash(sh, k, 73) % 100 < 16 {
                if let Some(cell) = catalog.pick_named(
                    DecalCategory::RoadPaint,
                    "road_line_yellow",
                    ihash(sh, k, 79),
                ) {
                    let size = [3.0, 1.6];
                    local.push(make_instance(cell, ground_point(0.0), n, t, size, 0.0, 1.0));
                }
            }
            // Zebra crossing fragments near section ends (junctions).
            if (s < 5.5 || s > length - 5.5) && ihash(sh, k, 83) % 100 < 42 {
                if let Some(cell) =
                    catalog.pick_named(DecalCategory::RoadPaint, "road_zebra", ihash(sh, k, 89))
                {
                    let lateral = if ihash(sh, k, 97) % 2 == 0 {
                        0.0
                    } else {
                        half_cw * 0.45
                    };
                    local.push(make_instance(
                        cell,
                        ground_point(lateral),
                        n,
                        t,
                        scaled_size(cell, 1.0),
                        0.0,
                        1.0,
                    ));
                }
            }

            // --- Pavements either side: grime, cracks, covers, flyers ---
            for side_index in 0..2u32 {
                let sign = if side_index == 0 { -1.0 } else { 1.0 };
                let pavement_lat = sign * (corridor_half - 0.8).max(half_cw + 0.35);
                let p_pos = ground_point(pavement_lat);
                let r = ihash(sh, k, 101 + side_index * 37) % 100;
                let salt = 103 + side_index * 41;
                if r < 15 {
                    if let Some(cell) = catalog.pick(DecalCategory::Stain, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.8),
                            random_rotation(sh, k, salt + 1),
                            1.0,
                        ));
                    }
                } else if r < 27 {
                    if let Some(cell) = catalog.pick(DecalCategory::Crack, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.8),
                            random_rotation(sh, k, salt + 2),
                            1.0,
                        ));
                    }
                } else if r < 31 {
                    if let Some(cell) = catalog.pick(DecalCategory::Manhole, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 1.0),
                            0.0,
                            1.0,
                        ));
                    }
                } else if r < 35 {
                    if let Some(cell) = catalog.pick(DecalCategory::Poster, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.55),
                            random_rotation(sh, k, salt + 3),
                            0.95,
                        ));
                    }
                } else if r < 39 {
                    if let Some(cell) = catalog.pick(DecalCategory::Graffiti, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.7),
                            random_rotation(sh, k, salt + 4),
                            0.9,
                        ));
                    }
                } else if r < 42 {
                    if let Some(cell) = catalog.pick(DecalCategory::Oil, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.7),
                            random_rotation(sh, k, salt + 5),
                            1.0,
                        ));
                    }
                }
            }
        } else {
            // --- Foot ways: two lateral slots ---
            for slot in 0..2u32 {
                let sign = if slot == 0 { -1.0 } else { 1.0 };
                let lateral = sign * (corridor_half * 0.45).max(0.3);
                let p_pos = ground_point(lateral);
                let r = ihash(sh, k, 131 + slot * 43) % 100;
                let salt = 137 + slot * 47;
                if r < 14 {
                    if let Some(cell) = catalog.pick(DecalCategory::Stain, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.85),
                            random_rotation(sh, k, salt + 1),
                            1.0,
                        ));
                    }
                } else if r < 26 {
                    if let Some(cell) = catalog.pick(DecalCategory::Crack, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.85),
                            random_rotation(sh, k, salt + 2),
                            1.0,
                        ));
                    }
                } else if r < 31 {
                    if let Some(cell) = catalog.pick(DecalCategory::Poster, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.55),
                            random_rotation(sh, k, salt + 3),
                            0.95,
                        ));
                    }
                } else if r < 36 {
                    if let Some(cell) = catalog.pick(DecalCategory::Graffiti, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.75),
                            random_rotation(sh, k, salt + 4),
                            0.9,
                        ));
                    }
                } else if r < 39 {
                    if let Some(cell) = catalog.pick(DecalCategory::Manhole, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 1.0),
                            0.0,
                            1.0,
                        ));
                    }
                } else if r < 42 {
                    if let Some(cell) = catalog.pick(DecalCategory::Oil, ihash(sh, k, salt)) {
                        local.push(make_instance(
                            cell,
                            p_pos,
                            n,
                            t,
                            scaled_size(cell, 0.75),
                            random_rotation(sh, k, salt + 5),
                            1.0,
                        ));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_finite_instance(d: &DecalInstance) -> bool {
        d.pos.iter().all(|v| v.is_finite())
            && d.normal.iter().all(|v| v.is_finite())
            && d.tangent.iter().all(|v| v.is_finite())
            && d.size.iter().all(|v| v.is_finite() && *v > 0.0)
            && d.atlas_rect.iter().all(|v| v.is_finite())
            && d.rotation.is_finite()
            && d.opacity.is_finite()
            && d.roughness.is_finite()
    }

    #[test]
    fn manifest_catalog_covers_every_category_and_grid_cell() {
        let catalog = DecalCatalog::global();
        assert!(!catalog.cells().is_empty());
        for category in DecalCategory::ALL {
            assert!(
                catalog.category_cells(category).next().is_some(),
                "category {} has no atlas cell",
                category.as_str()
            );
        }
        for cell in catalog.cells() {
            let [col, row] = cell.cell;
            assert!(col < ATLAS_GRID && row < ATLAS_GRID);
            let expected = cell_rect(col, row);
            assert_eq!(cell.rect, expected);
            for (index, v) in cell.rect.iter().enumerate() {
                let limit = if index < 2 {
                    1.0 - ATLAS_CELL_UV + 1e-6
                } else {
                    ATLAS_CELL_UV
                };
                assert!(
                    *v >= 0.0 && *v <= limit.max(ATLAS_CELL_UV),
                    "rect component out of range"
                );
            }
            assert!(cell.world_size_m > 0.0);
            assert!((0.0..=1.0).contains(&cell.opacity));
            assert!((0.0..=1.0).contains(&cell.roughness));
        }
        // Every manifest cell lands in a unique grid slot.
        let mut slots: Vec<u32> = catalog
            .cells()
            .iter()
            .map(|cell| cell.cell[1] * ATLAS_GRID + cell.cell[0])
            .collect();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), catalog.cells().len());
    }

    #[test]
    fn placement_is_deterministic() {
        let a = build_ground_decals();
        let b = build_ground_decals();
        assert!(!a.is_empty());
        assert_eq!(a.len(), b.len());
        assert_eq!(a, b, "two builds must be byte-identical");
        // Cached accessor returns the same data.
        assert_eq!(ground_decals(), a);
    }

    #[test]
    fn total_and_category_counts_stay_in_budget() {
        let stats = ground_decal_stats();
        println!("{}", stats.summary());
        assert!(
            stats.total >= 2000,
            "total {} below 2000 floor",
            stats.total
        );
        assert!(
            stats.total <= MAX_GROUND_DECALS,
            "total {} above cap {}",
            stats.total,
            MAX_GROUND_DECALS
        );
        assert!((2000..=4000).contains(&MAX_GROUND_DECALS));
        for category in DecalCategory::ALL {
            assert!(
                stats.by_category[category.index()] > 0,
                "category {} missing from placement",
                category.as_str()
            );
        }
        assert!(stats.plaza > 0 && stats.street > 0 && stats.wall > 0);
    }

    #[test]
    fn plaza_density_meets_floor_and_lift_is_in_range() {
        let decals = ground_decals();
        let (x0, x1, z0, z1) = geography_cq::plaza_rect_m();
        let deck = geography_cq::plaza_walk_y();
        let area = (x1 - x0) * (z1 - z0);
        let mut plaza_flat = 0usize;
        for d in &decals {
            let in_rect = d.pos[0] >= x0 && d.pos[0] <= x1 && d.pos[2] >= z0 && d.pos[2] <= z1;
            if in_rect && d.normal[1] > 0.9 {
                plaza_flat += 1;
                let lift = d.pos[1] - deck;
                assert!(
                    (DECAL_LIFT_MIN_M - 1e-5..=DECAL_LIFT_MIN_M + 4.0 * DECAL_LIFT_STEP_M + 1e-5)
                        .contains(&lift),
                    "plaza decal lift {lift} outside 0.02..0.04 m"
                );
            }
        }
        let required = (area / 25.0).ceil() as usize;
        assert!(
            plaza_flat >= required,
            "plaza decals {plaza_flat} below density floor {required} for {area:.0} m2"
        );
    }

    #[test]
    fn atlas_rects_match_manifest_and_all_fields_are_finite() {
        let catalog = DecalCatalog::global();
        let rects: Vec<[f32; 4]> = catalog.cells().iter().map(|cell| cell.rect).collect();
        let decals = ground_decals();
        for (i, d) in decals.iter().enumerate() {
            assert!(
                is_finite_instance(d),
                "decal {i} has non-finite or invalid field: {d:?}"
            );
            for v in d.atlas_rect {
                assert!(
                    (0.0..=1.0).contains(&v),
                    "decal {i} atlas_rect out of [0,1]"
                );
            }
            assert!(
                (d.atlas_rect[2] - ATLAS_CELL_UV).abs() < 1e-6
                    && (d.atlas_rect[3] - ATLAS_CELL_UV).abs() < 1e-6,
                "decal {i} atlas_rect size is not one cell"
            );
            assert!(
                rects.iter().any(|rect| rect
                    .iter()
                    .zip(d.atlas_rect.iter())
                    .all(|(a, b)| (a - b).abs() < 1e-6)),
                "decal {i} atlas_rect {:?} does not match a manifest cell",
                d.atlas_rect
            );
            // Orientation frame sanity: normal and tangent are unit length.
            let n = Vec3::from_array(d.normal);
            let t = Vec3::from_array(d.tangent);
            assert!((n.length() - 1.0).abs() < 1e-3, "decal {i} normal not unit");
            assert!(
                (t.length() - 1.0).abs() < 1e-3,
                "decal {i} tangent not unit"
            );
            assert!((0.0..=1.0).contains(&d.opacity));
            assert!((0.0..=1.0).contains(&d.roughness));
            // Ground decals sit close to the terrain band (no floating decals).
            assert!(
                d.pos[1] > -20.0 && d.pos[1] < 400.0,
                "decal {i} height out of world"
            );
        }
    }
}
