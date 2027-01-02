//! v0.2.13 W7: debug building-number layer.
//!
//! The owner walks the Chongqing CBD and needs a stable number on every
//! building so a later facade/texture pass can be aimed at "building 42"
//! without guessing from a screenshot. The number is a 1-based rank in the
//! active lot document sorted by *identity* (OSM way id, then the editor lot
//! id, then the frozen `v023/lot/...` key), never by draw or chunk order.
//! [`export_json`] writes that same mapping (number -> lot id -> name ->
//! anchor) under `docs/`.
//!
//! The layer is deliberately self-contained: the only integration points are
//! the `pub mod` line in [`super`](crate::city_chunks) and the toggle/draw
//! calls in `main.rs`. It draws through the shared [`Hud2d`] text path and
//! never touches the `hud_view` reducers.

use glam::{Mat4, Vec3, Vec4};

use engine_render::{Hud2d, UiLayout};

use super::{BuildingLotsDocument, LotRow, archetypes, district_plan, geography_cq};

/// Hard cap on labels drawn in one frame, so a wide plaza view cannot flood the
/// HUD vertex buffer or the per-glyph text loop.
pub const MAX_LABELS: usize = 24;
/// Labels beyond this distance are culled before projection.
pub const MAX_LABEL_DIST_M: f32 = 240.0;
/// Minimum dot between the camera forward axis and the label direction. This is
/// the cheap "depth of field of view" guard: labels in the outer ~35 % of the
/// frame still project, but are skipped so the edges stay readable.
const MIN_FORWARD_DOT: f32 = 0.35;
/// Projected NDC margin; keeps a label from half-hanging off the viewport.
const NDC_EDGE: f32 = 0.94;

/// One building's debug identity. The exported anchor is the roof plane plus a
/// 1.5 m margin; the on-screen pill uses [`label_anchor`](Self::label_anchor),
/// the same vertical axis capped to a readable facade band.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildingLabel {
    /// Stable display number: rank in canonical identity order, 1-based.
    pub number: u32,
    /// Durable identity a facade/texture pass can key on.
    pub stable_key: String,
    /// Editor record id when the plan carries one.
    pub lot_id: Option<String>,
    /// OSM way id; the Chongqing skyline/facade tables key on this.
    pub osm_id: Option<u64>,
    pub chunk: (i16, i16),
    /// Plan-row id (`LotRow::id`), unique only inside its chunk.
    pub row_id: u32,
    /// Human-readable name (OSM `name`); empty for most generated parcels.
    pub name: String,
    /// Roof anchor in world space (stable identity point, exported).
    pub anchor: Vec3,
    /// Screen anchor: the same vertical axis, capped to a readable facade band.
    /// Low-rise blocks label at their roof; towers label 28 m above their
    /// measured base so a walking view can read the pill without craning up.
    pub label_anchor: Vec3,
    /// Roof plane in metres above the river datum.
    pub roof_y: f32,
}

/// Camera inputs needed by the screen-space projection. `view_proj` is the same
/// matrix the HUD overlays use (`DirectX`-style depth, z in `0..1`).
#[derive(Clone, Copy, Debug)]
pub struct LabelCamera {
    pub eye: Vec3,
    pub forward: Vec3,
    pub view_proj: Mat4,
}

/// One accepted on-screen label.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelPlacement {
    /// Index into the source label slice.
    pub label: usize,
    pub number: u32,
    pub sx: f32,
    pub sy: f32,
    pub distance: f32,
}

/// Pure key gate shared by the gameplay and pause paths. A focused text field
/// (lobby room code / name, splash menu, or any other modal editor) suppresses
/// the toggle.
pub fn toggle_pressed(pressed: bool, text_focus: bool) -> bool {
    pressed && !text_focus
}

/// Every building in the shipped Chongqing slice, numbered in identity order.
///
/// Uses the reconciled document (reference-layout moves applied), the same rows
/// [`geography_cq::chunk_plans`] builds, so a label cannot point at a parcel the
/// renderer dropped.
pub fn collect_cq() -> Vec<BuildingLabel> {
    collect_document(geography_cq::lots(), true)
}

/// Buildings of the active city. The Chongqing slice is the target; the Hong
/// Kong plan works too so the toggle never renders an empty layer by accident.
pub fn collect_active() -> Vec<BuildingLabel> {
    if geography_cq::active() {
        collect_cq()
    } else {
        collect_document(super::building_lots(), false)
    }
}

/// Stable identity string for one plan row.
fn stable_key(chunk: (i16, i16), row: &LotRow) -> String {
    if let Some(osm) = row.osm_id {
        return format!("osm:{osm}");
    }
    if let Some(id) = row.lot_id.as_deref().filter(|id| !id.is_empty()) {
        return format!("lot:{id}");
    }
    district_plan::legacy_lot_id(chunk, row.id)
}

/// Height above the measured base where a tall facade gets its on-screen pill.
/// The roof remains the exported identity anchor; this band keeps street-level
/// views readable (a 340 m tower's roof is rarely inside a walking frame).
pub const FACADE_LABEL_BAND_M: f32 = 28.0;

/// Roof and facade anchors for one plan row. Chongqing bases the building on the
/// measured terrain under its footprint; Hong Kong keeps the chunk plate at
/// y = 0.
fn roof_anchor(_chunk: (i16, i16), row: &LotRow, cq: bool) -> (Vec3, Vec3, f32) {
    let (base, height) = if cq {
        (
            geography_cq::lot_base_y(row),
            geography_cq::lot_height(row).max(3.0),
        )
    } else {
        (0.0, row.height_m.max(3.0))
    };
    let roof = base + height;
    let label_y = base + height.min(FACADE_LABEL_BAND_M);
    (
        Vec3::new(row.center[0], roof + 1.5, row.center[1]),
        Vec3::new(row.center[0], label_y + 1.5, row.center[1]),
        roof,
    )
}

/// Number rows in canonical identity order. The sort key includes the chunk and
/// row id as tie-breakers, so duplicate OSM ids (or hand-authored rows without
/// one) can never make the output depend on iteration order.
fn number_rows(rows: Vec<((i16, i16), LotRow)>, cq: bool) -> Vec<BuildingLabel> {
    let mut keyed: Vec<(String, (i16, i16), u32, LotRow)> = rows
        .into_iter()
        .map(|(chunk, row)| (stable_key(chunk, &row), chunk, row.id, row))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    keyed
        .into_iter()
        .enumerate()
        .map(|(index, (key, chunk, row_id, row))| {
            let (anchor, label_anchor, roof_y) = roof_anchor(chunk, &row, cq);
            BuildingLabel {
                number: index as u32 + 1,
                stable_key: key,
                lot_id: row.lot_id.clone().filter(|id| !id.is_empty()),
                osm_id: row.osm_id,
                chunk,
                row_id,
                name: row.name.clone(),
                anchor,
                label_anchor,
                roof_y,
            }
        })
        .collect()
}

fn collect_document(document: &BuildingLotsDocument, cq: bool) -> Vec<BuildingLabel> {
    let rows = document
        .chunks
        .iter()
        .flat_map(|chunk| {
            chunk.lots.iter().filter_map(|row| {
                // Skip anything the plan compiler cannot build, so the layer
                // never numbers a parcel that has no mesh.
                archetypes::Archetype::parse(&row.archetype)?;
                Some(((chunk.cx, chunk.cz), row.clone()))
            })
        })
        .collect();
    number_rows(rows, cq)
}

/// Cull and project labels for one frame. Returns at most `max_labels` entries,
/// ordered far-to-near so the nearest pill wins any overlap.
///
/// Culling is deliberately cheap: distance (no raycast), frustum clip (via the
/// shared view-projection), forward-axis dot, and NDC margins. There is no
/// per-triangle occlusion query.
pub fn select_labels(
    labels: &[BuildingLabel],
    camera: &LabelCamera,
    viewport: (f32, f32),
    max_labels: usize,
) -> Vec<LabelPlacement> {
    if max_labels == 0 || viewport.0 <= 0.0 || viewport.1 <= 0.0 {
        return Vec::new();
    }
    let forward = camera.forward.normalize_or_zero();
    let mut out = Vec::with_capacity(max_labels);
    for (index, label) in labels.iter().enumerate() {
        let offset = label.label_anchor - camera.eye;
        let distance = offset.length();
        if distance <= 0.01 || distance > MAX_LABEL_DIST_M {
            continue;
        }
        if forward.dot(offset / distance) < MIN_FORWARD_DOT {
            continue;
        }
        let clip = camera.view_proj * Vec4::from((label.label_anchor, 1.0));
        if clip.w <= 0.2 {
            continue;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.x.abs() > NDC_EDGE || ndc.y.abs() > NDC_EDGE {
            continue;
        }
        if !(0.0..1.0).contains(&ndc.z) {
            continue;
        }
        out.push(LabelPlacement {
            label: index,
            number: label.number,
            sx: (ndc.x * 0.5 + 0.5) * viewport.0,
            sy: (0.5 - ndc.y * 0.5) * viewport.1,
            distance,
        });
    }
    out.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    out.truncate(max_labels);
    out.sort_by(|a, b| b.distance.total_cmp(&a.distance));
    out
}

/// Placement with the off switch applied. Split from [`select_labels`] so the
/// "off draws nothing" rule is testable without a GPU.
pub fn placements(
    enabled: bool,
    labels: &[BuildingLabel],
    camera: &LabelCamera,
    viewport: (f32, f32),
    max_labels: usize,
) -> Vec<LabelPlacement> {
    if !enabled {
        return Vec::new();
    }
    select_labels(labels, camera, viewport, max_labels)
}

/// Draws the layer through the shared HUD text path. Returns the number of
/// labels drawn (0 when the layer is off, before any allocation).
pub fn draw(
    hud: &mut Hud2d,
    layout: &UiLayout,
    labels: &[BuildingLabel],
    camera: &LabelCamera,
    enabled: bool,
) -> usize {
    let placed = placements(enabled, labels, camera, layout.physical, MAX_LABELS);
    if placed.is_empty() {
        return 0;
    }
    let em = layout.text_em(1.15);
    for placement in &placed {
        let name = &labels[placement.label].name;
        let text = if name.is_empty() {
            format!("#{}", placement.number)
        } else {
            format!("#{} {}", placement.number, truncate_name(name, 18))
        };
        let width = hud.measure_text(&text, em) + layout.px(10.0);
        let height = layout.px(16.0);
        let x = (placement.sx - width * 0.5).round();
        let y = (placement.sy - height * 0.5).round();
        hud.push_rect(x, y, width, height, [0.02, 0.07, 0.08, 0.86]);
        hud.push_text(
            x + layout.px(5.0),
            y + layout.px(2.0),
            em,
            &text,
            [0.55, 0.98, 0.92, 0.98],
        );
    }
    placed.len()
}

fn truncate_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_string();
    }
    let mut out: String = name.chars().take(max_chars.saturating_sub(2)).collect();
    out.push_str("..");
    out
}

/// Log lines tying a screenshot to the exported list. The `#N` token matches the
/// pill drawn in-game.
pub fn log_lines(labels: &[BuildingLabel]) -> Vec<String> {
    labels
        .iter()
        .map(|label| {
            format!(
                "[labels] #{} key={} lot={:?} name={:?} roof=({:.2},{:.2},{:.2}) facade=({:.2},{:.2},{:.2}) chunk=({},{}) row={}",
                label.number,
                label.stable_key,
                label.lot_id,
                label.name,
                label.anchor.x,
                label.anchor.y,
                label.anchor.z,
                label.label_anchor.x,
                label.label_anchor.y,
                label.label_anchor.z,
                label.chunk.0,
                label.chunk.1,
                label.row_id
            )
        })
        .collect()
}

/// Prints the full mapping once, when the layer is switched on.
pub fn log_list(labels: &[BuildingLabel]) {
    println!(
        "[labels] layer on: {} buildings numbered by identity (osm/lot/row), cap {} within {} m",
        labels.len(),
        MAX_LABELS,
        MAX_LABEL_DIST_M as u32
    );
    for line in log_lines(labels) {
        println!("{line}");
    }
}

fn q2(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

/// Machine-readable export. Kept byte-stable so a test can compare it with the
/// committed `docs/` copy and a script can regenerate it. `city` is explicit so
/// the committed slice list cannot be mislabelled by whatever map the process
/// happens to have active.
pub fn export_json(city: &str, labels: &[BuildingLabel]) -> String {
    let rows: Vec<serde_json::Value> = labels
        .iter()
        .map(|label| {
            serde_json::json!({
                "number": label.number,
                "stable_key": label.stable_key,
                "lot_id": label.lot_id,
                "osm_id": label.osm_id,
                "chunk": [label.chunk.0, label.chunk.1],
                "row_id": label.row_id,
                "name": label.name,
                "anchor": [q2(label.anchor.x), q2(label.anchor.y), q2(label.anchor.z)],
                "label_anchor": [q2(label.label_anchor.x), q2(label.label_anchor.y), q2(label.label_anchor.z)],
                "roof_y": q2(label.roof_y),
            })
        })
        .collect();
    let document = serde_json::json!({
        "schema": 1,
        "city": city,
        "source": "crates/GTCSA/src/city_chunks/building_labels.rs",
        "number_rule": "1-based rank of the building in the active lot document sorted by stable identity (osm:<id>, then lot:<id>, then v023/lot/<cx>,<cz>/<row>), independent of chunk/draw order",
        "cap": MAX_LABELS,
        "max_distance_m": MAX_LABEL_DIST_M,
        "labels": rows,
    });
    format!(
        "{}\n",
        serde_json::to_string_pretty(&document).expect("label export is serialisable")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u32, osm: Option<u64>, name: &str, center: [f32; 2]) -> LotRow {
        LotRow {
            id,
            lot_id: None,
            name: name.to_string(),
            support_level_m: Some(20.0),
            archetype: "glass_curtain_wall_tower".into(),
            center,
            size: [20.0, 20.0],
            yaw_rad: 0.0,
            floors: 20,
            height_m: 60.0,
            osm_id: osm,
            height_source: Some("osm_height".into()),
            layout_seed: None,
        }
    }

    fn test_camera() -> LabelCamera {
        let eye = Vec3::new(0.0, 2.0, 0.0);
        let view = glam::camera::rh::view::look_at_mat4(eye, eye + Vec3::NEG_Z, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(
            76f32.to_radians(),
            16.0 / 9.0,
            0.08,
            1200.0,
        );
        LabelCamera {
            eye,
            forward: Vec3::NEG_Z,
            view_proj: proj * view,
        }
    }

    fn synthetic_labels(count: usize) -> Vec<BuildingLabel> {
        (0..count)
            .map(|index| BuildingLabel {
                number: index as u32 + 1,
                stable_key: format!("test:{index}"),
                lot_id: None,
                osm_id: None,
                chunk: (0, 0),
                row_id: index as u32,
                name: String::new(),
                // All in front of the camera, inside the distance cap.
                anchor: Vec3::new((index as f32 % 7.0) * 0.5 - 1.5, 4.0, -5.0 - index as f32),
                label_anchor: Vec3::new((index as f32 % 7.0) * 0.5 - 1.5, 4.0, -5.0 - index as f32),
                roof_y: 4.0,
            })
            .collect()
    }

    #[test]
    fn numbering_is_stable_across_chunk_order_and_runs() {
        let a = ((0, 1), row(0, Some(900), "A", [10.0, 10.0]));
        let b = ((3, 2), row(4, Some(100), "B", [30.0, 40.0]));
        let c = ((3, 2), row(9, None, "", [50.0, 60.0]));
        let first = number_rows(vec![a.clone(), b.clone(), c.clone()], true);
        let again = number_rows(vec![a.clone(), b.clone(), c.clone()], true);
        let shuffled = number_rows(vec![c, a, b], true);
        assert_eq!(first, again, "two runs must number identically");
        assert_eq!(first, shuffled, "chunk order must not change numbers");
        let numbers: Vec<(String, u32)> = first
            .iter()
            .map(|label| (label.stable_key.clone(), label.number))
            .collect();
        assert_eq!(
            numbers,
            vec![
                ("osm:100".to_string(), 1),
                ("osm:900".to_string(), 2),
                ("v023/lot/3,2/9".to_string(), 3),
            ]
        );
    }

    #[test]
    fn toggle_off_draws_nothing() {
        let labels = synthetic_labels(4);
        let camera = test_camera();
        assert!(
            placements(false, &labels, &camera, (1920.0, 1080.0), MAX_LABELS).is_empty(),
            "the off state must not produce a single placement"
        );
        assert!(!placements(true, &labels, &camera, (1920.0, 1080.0), MAX_LABELS).is_empty());
    }

    #[test]
    fn focused_text_field_suppresses_the_toggle() {
        assert!(!toggle_pressed(true, true));
        assert!(toggle_pressed(true, false));
        assert!(!toggle_pressed(false, false));
    }

    #[test]
    fn label_count_respects_the_cap() {
        let labels = synthetic_labels(100);
        let camera = test_camera();
        let placed = placements(true, &labels, &camera, (1920.0, 1080.0), MAX_LABELS);
        assert_eq!(placed.len(), MAX_LABELS);
        assert!(placed.len() <= MAX_LABELS);
        // Far-to-near order keeps the nearest pill on top.
        assert!(placed.first().unwrap().distance >= placed.last().unwrap().distance);
    }

    #[test]
    fn distance_and_back_culling_drop_labels() {
        let camera = test_camera();
        let mut labels = synthetic_labels(3);
        labels[0].anchor = Vec3::new(0.0, 4.0, 5.0); // behind the camera
        labels[0].label_anchor = labels[0].anchor;
        labels[1].anchor = Vec3::new(0.0, 4.0, -(MAX_LABEL_DIST_M + 5.0));
        labels[1].label_anchor = labels[1].anchor;
        labels[2].anchor = Vec3::new(0.0, 4.0, -20.0);
        labels[2].label_anchor = labels[2].anchor;
        let placed = placements(true, &labels, &camera, (1920.0, 1080.0), MAX_LABELS);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].label, 2);
    }

    #[test]
    fn exported_list_matches_the_committed_document() {
        let generated = export_json(geography_cq::MAP_ID, &collect_cq());
        let committed = include_str!("../../../../docs/v0.2.13-building-labels.json");
        assert_eq!(
            generated, committed,
            "regenerate docs/v0.2.13-building-labels.json with \
             GTCSA_WRITE_LABEL_EXPORT=1 cargo test -p GTCSA --bin GTCSA \
             exported_list_matches_the_committed_document -- --ignored"
        );
    }

    #[test]
    #[ignore]
    fn regenerate_exported_list() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/v0.2.13-building-labels.json"
        );
        if std::env::var("GTCSA_WRITE_LABEL_EXPORT").as_deref() != Ok("1") {
            eprintln!("set GTCSA_WRITE_LABEL_EXPORT=1 to rewrite {path}");
            return;
        }
        std::fs::write(path, export_json(geography_cq::MAP_ID, &collect_cq()))
            .expect("write label export");
        eprintln!("wrote {path}");
    }
}
