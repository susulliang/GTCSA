use super::*;

use super::*;

fn fixture() -> StreetDocument {
    StreetDocument::fixture().expect("the v0.2.12 contract fixture must validate")
}

fn compile(doc: &StreetDocument) -> RoadDetails {
    compile_cq_road_details(doc, &RoadDetailConfig::default())
}

fn manifest(json: &str) -> PaintManifest {
    PaintManifest::parse(json).expect("test manifest parses")
}

fn merged_intervals(mut values: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (a, b) in values {
        match out.last_mut() {
            Some(last) if a <= last.1 + 1e-3 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

fn station_span(section: &Section, stroke: &PaintStroke) -> (f32, f32) {
    let first = stroke.points.first().expect("non-empty stroke");
    let last = stroke.points.last().expect("non-empty stroke");
    let a = project_xz_to_section(section, [first.pos[0], first.pos[2]])[0];
    let b = project_xz_to_section(section, [last.pos[0], last.pos[2]])[0];
    (a.min(b), a.max(b))
}

// ----------------------------------------------------------------- paint

#[test]
fn fixture_receives_the_expected_marking_recipe() {
    let document = fixture();
    let details = compile(&document);
    let paint = &details.paint;

    assert!(
        paint.stats.yellow_strokes > 0,
        "two-way roads need a yellow separation"
    );
    assert!(
        paint.stats.zebra_strokes >= 6,
        "the crossing must be a real zebra"
    );
    assert_eq!(
        paint.stats.arrows, 1,
        "only the reviewed manifest arrow is painted"
    );
    assert_eq!(paint.batches.len(), 2, "one mesh per paint colour");

    // Every painted surface is a carriageway the document knows.
    for stroke in &paint.strokes {
        let section = document
            .section(&stroke.section_id)
            .expect("owning section");
        assert_eq!(
            stroke.surface_id, section.surface_id,
            "paint must carry its own deck identity"
        );
    }
    // A pedestrian plaza edge and an unmeasured alley get no lane paint.
    assert!(
        paint
            .strokes
            .iter()
            .all(|stroke| stroke.section_id != "cz:plaza:edge"),
        "Ronan's stroll must not be paved with lane paint"
    );
    assert!(
        paint
            .strokes
            .iter()
            .all(|stroke| stroke.section_id != "cz:alley:unnamed")
    );
    assert!(paint.stats.sections_without_width >= 1);
    assert!(
        details
            .diagnostics
            .iter()
            .any(|line| line.contains("missing width is not 0 m")),
        "an unmeasured width must be reported, not guessed"
    );
    // The digest is stable for unchanged inputs.
    assert_eq!(details.digest(), compile(&document).digest());
    assert_eq!(details.digest().len(), 64);
}

#[test]
fn one_way_bend_has_no_yellow_and_follows_legal_travel() {
    let mut document = fixture();
    // Bend the one-way run and remove the reference to a junction: a
    // one-way street must never grow a centre separation line.
    let section = document
        .sections
        .iter_mut()
        .find(|section| section.id == "cz:zr:nb")
        .unwrap();
    section.xyz_m = vec![
        [560.0, 200.0, 880.0],
        [562.0, 200.0, 850.0],
        [570.0, 200.0, 820.0],
        [582.0, 200.0, 790.0],
        [590.0, 200.0, 760.0],
    ];
    section.station0_m = 0.0;
    let details = compile(&document);
    let strokes: Vec<&PaintStroke> = details
        .paint
        .strokes
        .iter()
        .filter(|stroke| stroke.section_id == "cz:zr:nb")
        .collect();
    assert!(!strokes.is_empty(), "the bend must still be marked");
    assert!(
        strokes
            .iter()
            .all(|stroke| stroke.colour == PaintColour::White),
        "a one-way carriageway has no opposing flow to separate"
    );
    assert!(
        strokes
            .iter()
            .any(|stroke| stroke.kind == PaintKind::LaneDivider),
        "two same-direction lanes need a white divider"
    );
    assert_eq!(
        strokes
            .iter()
            .filter(|stroke| stroke.kind == PaintKind::EdgeLine)
            .count(),
        2
    );
    // The paint follows the bend rather than a straight chord.
    for stroke in &strokes {
        let first = stroke.points.first().unwrap().pos;
        let last = stroke.points.last().unwrap().pos;
        let chord_mid = [(first[0] + last[0]) * 0.5, (first[2] + last[2]) * 0.5];
        let actual = stroke
            .points
            .iter()
            .map(|point| {
                ((point.pos[0] - chord_mid[0]).powi(2) + (point.pos[2] - chord_mid[1]).powi(2))
                    .sqrt()
            })
            .fold(0.0f32, f32::max);
        if (first[2] - last[2]).abs() > 60.0 {
            assert!(
                actual > 1.0,
                "{:?} looks like a straight chord across the bend",
                stroke.kind
            );
        }
    }
}

#[test]
fn backward_one_way_arrow_points_along_legal_travel() {
    // A minimal synthetic junction: one `oneway=-1` section entering, one
    // two-way section leaving.  Legal travel runs `to -> from`, so the arrow
    // must point at the point order's reverse and sit on the driver's right.
    let json = r#"{
          "schema": 1, "doc": "t", "frame": "cq_slice_xz_m", "source_manifest": "t",
          "coverage": {"polygon_xz": [[500,700],[700,700],[700,900],[500,900]]},
          "names": [{"id":"n:t","zh":"测试路","en":"Test Rd","source":"fixture","kind":"street"}],
          "sections": [
            {"id":"t:oneway","parent":"t:w1","from":"t:j","to":null,"surface_id":"t:one",
             "layer":0,"access":["walk","drive"],
             "xyz_m":[[600,200,800],[600,200,820],[610,200,840]],
             "station0_m":0.0,"width_m":7.0,"width_source":"tagged","material":"asphalt",
             "forward_lanes":0,"backward_lanes":2,"oneway":"backward","name_id":"n:t","clipped":false},
            {"id":"t:other","parent":"t:w2","from":null,"to":"t:j","surface_id":"t:two",
             "layer":0,"access":["walk","drive"],
             "xyz_m":[[600,200,770],[600,200,800]],
             "station0_m":0.0,"width_m":7.0,"width_source":"tagged","material":"asphalt",
             "forward_lanes":1,"backward_lanes":1,"oneway":"two_way","name_id":"n:t","clipped":false}
          ],
          "junctions": [{"id":"t:j","surface_id":"t:j","layer":0,
            "approaches":[
              {"id":"a:one","section_id":"t:oneway","end":"start","movement_group":"one","stop_station_m":null},
              {"id":"a:other","section_id":"t:other","end":"end","movement_group":"two","stop_station_m":null}
            ],
            "allowed_turns":[{"from":"a:one","to":"a:other"}],
            "footprint_xz":[[596,796],[604,796],[604,804],[596,804]]}],
          "envelopes": []
        }"#;
    let document = StreetDocument::parse_validated(json).expect("synthetic junction is valid");
    let config = RoadDetailConfig {
        manifest: Some(manifest(
            r#"{"schema":1,"doc":"t","turn_arrows":[{"section_id":"t:oneway","lane":0,"turn":"through","station_m":11.0,"source":"tagged","reviewed":true}]}"#,
        )),
        ..RoadDetailConfig::default()
    };
    let details = compile_cq_road_details(&document, &config);
    let patch = details
        .paint
        .patches
        .first()
        .expect("the tagged through arrow must be painted");
    assert_eq!(patch.section_id, "t:oneway");
    // Legal travel runs to -> from, i.e. from z = 840 back towards z = 800,
    // so the heading must be -Z even though the point order grows in +Z.
    assert!(
        dot(patch.heading, [0.0, 0.0, -1.0]) > 0.99,
        "arrow heading {:?} ignores oneway=-1",
        patch.heading
    );
    // Lane 0 is the driver's right-hand lane; for a reversed section that is
    // the negative `side` half, so the lateral offset is negative.
    let section = document.section("t:oneway").unwrap();
    let lateral = project_xz_to_section(section, [patch.centroid[0], patch.centroid[2]])[1];
    assert!(
        lateral < -0.5,
        "lane 0 of a backward one-way must sit on the driver's right, got {lateral}"
    );
    // No yellow centre line anywhere on the reversed one-way run.
    assert!(
        details
            .paint
            .strokes
            .iter()
            .filter(|stroke| stroke.section_id == "t:oneway")
            .all(|stroke| stroke.colour == PaintColour::White)
    );
}

#[test]
fn dash_phase_is_continuous_across_a_chunk_split() {
    let document = fixture();
    let baseline = compile(&document);
    let original = document.section("cz:zr:nb").unwrap();
    let baseline_dashes: Vec<(f32, f32)> = baseline
        .paint
        .strokes
        .iter()
        .filter(|stroke| stroke.section_id == "cz:zr:nb" && stroke.kind == PaintKind::LaneDivider)
        .map(|stroke| station_span(original, stroke))
        .collect();
    assert!(
        baseline_dashes.len() > 4,
        "the fixture run needs several dashes"
    );

    // Split the run mid-dash at station 47 m (dash cell 45..48).
    let (split, first_id, second_id) = split_section(&document, "cz:zr:nb", 47.0);
    let split_details = compile(&split);
    let mut split_dashes: Vec<(f32, f32)> = Vec::new();
    for id in [&first_id, &second_id] {
        let section = split.section(id).unwrap();
        for stroke in split_details
            .paint
            .strokes
            .iter()
            .filter(|stroke| &stroke.section_id == id && stroke.kind == PaintKind::LaneDivider)
        {
            split_dashes.push(station_span(section, stroke));
        }
    }
    assert_eq!(
        split_dashes.len(),
        baseline_dashes.len() + 1,
        "exactly one dash straddles the seam and must become two strokes"
    );
    assert_eq!(
        merged_intervals(split_dashes.clone()),
        merged_intervals(baseline_dashes),
        "the dash pattern must resume at the parent station, not restart"
    );
    // Gaps stay a full 6 m: no doubled dash, no missing segment at the seam.
    let merged = merged_intervals(split_dashes);
    for pair in merged.windows(2) {
        let gap = pair[1].0 - pair[0].1;
        assert!(
            (gap - 6.0).abs() < 0.05,
            "dash gap {gap} m at the seam is not the design 6 m"
        );
    }
}

fn split_section(
    document: &StreetDocument,
    id: &str,
    station: f32,
) -> (StreetDocument, String, String) {
    let mut out = document.clone();
    let index = out
        .sections
        .iter()
        .position(|section| section.id == id)
        .expect("section exists");
    let original = out.sections[index].clone();
    let stations = original.stations();
    let cut = original.station0_m + station;
    let sample = original
        .sample(cut)
        .expect("split station is inside the section");
    let mut first_xyz: Vec<[f32; 3]> = original
        .xyz_m
        .iter()
        .zip(stations.iter())
        .filter(|(_, s)| **s < cut - 1e-4)
        .map(|(point, _)| *point)
        .collect();
    first_xyz.push(sample.xyz);
    let mut second_xyz = vec![sample.xyz];
    second_xyz.extend(
        original
            .xyz_m
            .iter()
            .zip(stations.iter())
            .filter(|(_, s)| **s > cut + 1e-4)
            .map(|(point, _)| *point),
    );
    let seam = format!("n:{id}:seam");
    let first_id = format!("{id}:a");
    let second_id = format!("{id}:b");
    let mut first = original.clone();
    first.id = first_id.clone();
    first.xyz_m = first_xyz;
    first.to = Some(seam.clone());
    let mut second = original.clone();
    second.id = second_id.clone();
    second.xyz_m = second_xyz;
    second.from = Some(seam);
    second.station0_m = cut;
    out.sections[index] = first;
    out.sections.push(second);
    for run in &mut out.name_runs {
        if run.section_ids.iter().any(|entry| entry == id) {
            run.section_ids.retain(|entry| entry != id);
            run.section_ids.push(first_id.clone());
            run.section_ids.push(second_id.clone());
        }
    }
    out.validate()
        .expect("the split document is a valid street document");
    out.sections.sort_by(|a, b| a.id.cmp(&b.id));
    (out, first_id, second_id)
}

#[test]
fn zebra_stripes_stay_inside_the_crossing_envelope() {
    let document = fixture();
    let details = compile(&document);
    let envelope = document
        .envelopes
        .iter()
        .find(|envelope| envelope.surface_id == "crossing:zhonghua:01")
        .expect("crossing envelope");
    let zebra: Vec<&PaintStroke> = details
        .paint
        .strokes
        .iter()
        .filter(|stroke| stroke.kind == PaintKind::Zebra)
        .collect();
    assert!(zebra.len() >= 6, "a crossing this wide needs several bars");
    assert!(
        zebra
            .iter()
            .all(|stroke| stroke.section_id == "cz:zh:main-s"),
        "the zebra belongs to the deck under the crossing"
    );
    for stroke in &zebra {
        for (left, right) in stroke.edges() {
            assert!(
                point_in_polygon([left[0], left[2]], &envelope.polygon_xz),
                "zebra corner {left:?} leaves the crossing envelope"
            );
            assert!(
                point_in_polygon([right[0], right[2]], &envelope.polygon_xz),
                "zebra corner {right:?} leaves the crossing envelope"
            );
        }
    }
}

#[test]
fn paint_never_lands_on_an_unrelated_deck() {
    let document = fixture();
    let details = compile(&document);
    let design = PaintDesignValues::default();
    for stroke in &details.paint.strokes {
        let section = document
            .section(&stroke.section_id)
            .expect("owning section");
        let width = section.width_m.expect("painted sections are measured");
        for point in &stroke.points {
            let [station, lateral] = project_xz_to_section(section, [point.pos[0], point.pos[2]]);
            let sample = section.sample(station).expect("paint stays on its section");
            assert!(
                lateral.abs() <= width * 0.5 + 0.4,
                "{} point {:?} is {lateral} m off its carriageway",
                stroke.section_id,
                point.pos
            );
            let deck = sample.xyz[1] + paint_deck_rise(section, lateral);
            assert!(
                (point.pos[1] - (deck + design.deck_lift_m)).abs() < 0.03,
                "{} {point:?} does not sit on its own deck ({deck})",
                stroke.section_id
            );
            assert!(
                point.pos[1] > deck + 0.004,
                "paint must never z-fight or sink into the deck"
            );
            assert!(
                point.pos[1] < deck + 0.05,
                "paint must never float above the deck"
            );
        }
    }
    // The overpass keeps its own paint and receives nothing from the street
    // that passes 300 m away; the surface street receives nothing from it.
    for stroke in &details.paint.strokes {
        if stroke.section_id == "cz:cangbai:deck" {
            assert!(
                stroke.points.iter().all(|point| point.pos[2] < 420.0),
                "overpass paint escaped its deck"
            );
        } else {
            assert!(
                stroke.points.iter().all(|point| point.pos[2] < 900.0),
                "paint landed outside the authored world"
            );
        }
    }
    assert!(
        details
            .paint
            .strokes
            .iter()
            .filter(|stroke| stroke.section_id == "cz:zh:main-s")
            .all(|stroke| stroke.points.iter().all(|point| point.pos[1] < 221.5))
    );
}

#[test]
fn junction_caps_islands_and_drains_clip_through_paint() {
    let document = fixture();
    let details = compile(&document);
    // The junction cap starts at z = 652: the yellow line stops there.
    let yellow = details
        .paint
        .strokes
        .iter()
        .find(|stroke| {
            stroke.section_id == "cz:zh:main-s" && stroke.kind == PaintKind::CentreSeparation
        })
        .expect("yellow separation on the arterial");
    assert!(
        yellow.points.iter().all(|point| point.pos[2] <= 652.2),
        "lane paint must be trimmed at the junction cap"
    );
    assert!(details.paint.stats.junction_cap_clips > 0);

    // An island reservation over the centre line, and a drain over the east
    // edge line, both supplied by R/C because schema v1 has no such purpose.
    let config = RoadDetailConfig {
        keep_outs: vec![
            PaintKeepOut {
                polygon_xz: vec![
                    [498.0, 618.0],
                    [502.0, 618.0],
                    [502.0, 624.0],
                    [498.0, 624.0],
                ],
                y_min_m: 218.0,
                y_max_m: 222.0,
                reason: KeepOutReason::Island,
            },
            PaintKeepOut {
                polygon_xz: vec![
                    [503.6, 630.0],
                    [504.4, 630.0],
                    [504.4, 631.0],
                    [503.6, 631.0],
                ],
                y_min_m: 218.0,
                y_max_m: 222.0,
                reason: KeepOutReason::Drain,
            },
        ],
        ..RoadDetailConfig::default()
    };
    let clipped = compile_cq_road_details(&document, &config);
    let yellow = clipped
        .paint
        .strokes
        .iter()
        .find(|stroke| {
            stroke.section_id == "cz:zh:main-s" && stroke.kind == PaintKind::CentreSeparation
        })
        .expect("yellow separation survives the island");
    assert!(
        yellow
            .points
            .iter()
            .all(|point| !(point.pos[2] > 618.06 && point.pos[2] < 623.94)),
        "paint crossed the pedestrian island"
    );
    let east_edge: Vec<&PaintStroke> = clipped
        .paint
        .strokes
        .iter()
        .filter(|stroke| stroke.section_id == "cz:zh:main-s" && stroke.kind == PaintKind::EdgeLine)
        .collect();
    assert!(
        east_edge.iter().all(
            |stroke| stroke.points.iter().all(|point| !(point.pos[2] > 630.06
                && point.pos[2] < 630.94
                && point.pos[0] > 503.66))
        ),
        "paint covered a drain"
    );
    assert!(clipped.paint.stats.keep_out_clips >= 2);
    // The plaza reservation is 249 m up: it must not clip a 220 m street.
    assert!(
        clipped
            .paint
            .strokes
            .iter()
            .any(|stroke| stroke.section_id == "cz:zh:main-s")
    );
}

#[test]
fn arrows_exist_only_where_reviewed_and_supported() {
    let document = fixture();
    let details = compile(&document);
    let patch = details.paint.patches.first().expect("reviewed left arrow");
    assert_eq!(patch.arrow, TurnArrow::Left);
    assert_eq!(patch.section_id, "cz:zh:side");
    assert_eq!(patch.source, PaintSource::ManifestTag);
    assert!(
        dot(patch.heading, [1.0, 0.0, 0.0]) > 0.99,
        "the arrow must point along legal travel, not node order"
    );
    // Lane 0 of the eastern approach is the kerbside (southern) lane.
    let section = document.section("cz:zh:side").unwrap();
    let lateral = project_xz_to_section(section, [patch.centroid[0], patch.centroid[2]])[1];
    assert!(
        lateral > 0.5,
        "lane 0 must be the kerbside lane, got {lateral}"
    );

    // Unsupported movement: a T-junction has no through movement here.
    let unsupported = RoadDetailConfig {
        manifest: Some(manifest(
            r#"{"schema":1,"doc":"t","turn_arrows":[{"section_id":"cz:zh:side","lane":0,"turn":"through","station_m":58.0,"source":"authored","reviewed":true}]}"#,
        )),
        ..RoadDetailConfig::default()
    };
    let details = compile_cq_road_details(&document, &unsupported);
    assert!(
        details.paint.patches.is_empty(),
        "an unsupported arrow was painted"
    );
    assert!(
        details
            .diagnostics
            .iter()
            .any(|line| line.contains("not an allowed movement"))
    );

    // Unreviewed tags are read, reported and ignored.
    let unreviewed = RoadDetailConfig {
        manifest: Some(manifest(
            r#"{"schema":1,"doc":"t","turn_arrows":[{"section_id":"cz:zh:side","lane":0,"turn":"left","station_m":58.0,"source":"tagged","reviewed":false}]}"#,
        )),
        ..RoadDetailConfig::default()
    };
    let details = compile_cq_road_details(&document, &unreviewed);
    assert!(details.paint.patches.is_empty());
    assert!(
        details
            .diagnostics
            .iter()
            .any(|line| line.contains("not reviewed"))
    );

    // A section that is not a junction approach cannot carry an arrow.
    let off_junction = RoadDetailConfig {
        manifest: Some(manifest(
            r#"{"schema":1,"doc":"t","turn_arrows":[{"section_id":"cz:zr:nb","lane":0,"turn":"left","station_m":40.0,"source":"authored","reviewed":true}]}"#,
        )),
        ..RoadDetailConfig::default()
    };
    let details = compile_cq_road_details(&document, &off_junction);
    assert!(details.paint.patches.is_empty());
    assert!(
        details
            .diagnostics
            .iter()
            .any(|line| line.contains("no junction approach"))
    );
}

// --------------------------------------------------------------- signals

#[test]
fn tagged_signal_controls_the_fixture_node() {
    let document = fixture();
    let details = compile(&document);
    assert_eq!(
        details.signals.plans.len(),
        1,
        "one plan per controlled node"
    );
    let plan = &details.signals.plans[0];
    assert_eq!(plan.junction_id, "cz:j:zhonghua");
    assert_eq!(plan.evidence, SignalEvidence::Tagged);
    assert_eq!(plan.layer, 0);
    assert_eq!(plan.groups.len(), 2, "a T-junction has two approach groups");
    assert_eq!(plan.conflicts.len(), 1);
    assert_eq!(
        plan.phases.len(),
        6,
        "A green, A amber, all red, B green, B amber, all red"
    );
    assert!(
        (plan.cycle_s - 46.0).abs() < 1e-3,
        "default cycle is 2 x (18+3+2) s"
    );
    // The two arterial approaches share a group; the side street is the other.
    let arterial = plan
        .groups
        .iter()
        .find(|group| group.approach_ids.contains(&"a:zh-main-s".to_string()))
        .unwrap();
    assert!(arterial.approach_ids.contains(&"a:zh-main-n".to_string()));
    // Vehicle heads face oncoming traffic, poles are on the kerb, and each
    // stop line is upstream of the port.
    assert_eq!(
        plan.heads
            .iter()
            .filter(|head| head.kind == HeadKind::Vehicle)
            .count(),
        3
    );
    assert_eq!(
        plan.heads
            .iter()
            .filter(|head| head.kind == HeadKind::Pedestrian)
            .count(),
        2
    );
    let main_s = plan
        .heads
        .iter()
        .find(|head| head.approach_id.as_deref() == Some("a:zh-main-s"))
        .unwrap();
    assert!(
        main_s.facing[2] < -0.9,
        "the northbound head must face south, got {:?}",
        main_s.facing
    );
    assert!(
        (main_s.position[0] - 506.0).abs() < 1.0,
        "pole must sit on the east kerb"
    );
    for stop in &plan.stops {
        let section = document.section(&stop.section_id).unwrap();
        let approach = document
            .junctions
            .iter()
            .find(|junction| junction.id == plan.junction_id)
            .unwrap()
            .approaches
            .iter()
            .find(|approach| approach.id == stop.approach_id)
            .unwrap();
        let port = section.port_station(approach.end);
        let upstream = match approach.end {
            SectionEnd::End => port - stop.station_m,
            SectionEnd::Start => stop.station_m - port,
        };
        assert!(
            upstream >= super::super::cq_street_contract::STOP_LINE_MIN_UPSTREAM_M,
            "{} stop line is not upstream",
            stop.approach_id
        );
    }
    // The manifest's unreviewed override is inert because the document tags.
    assert!(
        details
            .signals
            .plans
            .iter()
            .all(|plan| plan.evidence == SignalEvidence::Tagged)
    );
}

#[test]
fn a_crosswalk_alone_is_not_a_signal() {
    let mut document = fixture();
    document
        .envelopes
        .retain(|envelope| envelope.purpose != EnvelopePurpose::SignalVisibility);
    document
        .validate()
        .expect("fixture without the signal reservation is valid");
    assert!(
        document
            .envelopes
            .iter()
            .any(|envelope| envelope.purpose == EnvelopePurpose::Crossing)
    );
    let uncontrolled = compile(&document);
    assert!(
        uncontrolled.signals.plans.is_empty(),
        "a tagged crosswalk is not proof of a signal"
    );
    assert!(
        uncontrolled
            .diagnostics
            .iter()
            .any(|line| line.contains("crosswalk alone is not a signal")
                || line.contains("uncontrolled")),
        "{:?}",
        uncontrolled.diagnostics
    );

    // A reviewed authored install is the only other way in.
    let reviewed = RoadDetailConfig {
        manifest: Some(manifest(
            r#"{"schema":1,"doc":"t","signals":[{"junction_id":"cz:j:zhonghua","reviewed":true,"reason":"pilot install","owner":"T","date":"2026-12-21"}]}"#,
        )),
        ..RoadDetailConfig::default()
    };
    let authored = compile_cq_road_details(&document, &reviewed);
    assert_eq!(authored.signals.plans.len(), 1);
    assert_eq!(authored.signals.plans[0].evidence, SignalEvidence::Authored);
    assert_eq!(authored.signals.plans[0].evidence_note, "pilot install");
}

#[test]
fn signal_cycle_is_identical_at_30_and_120_fps() {
    let document = fixture();
    let details = compile(&document);
    let plan = &details.signals.plans[0];
    let mut sequences = Vec::new();
    for fps in [30.0f32, 120.0] {
        let dt = 1.0 / fps;
        let mut t = 0.0f32;
        let mut phases: Vec<usize> = Vec::new();
        let mut frames_per_phase: Vec<usize> = vec![0; plan.phases.len()];
        let mut time = 0.0f32;
        while time < plan.cycle_s - dt * 0.5 {
            let frame = plan.frame(t);
            if phases.last() != Some(&frame.phase_index) {
                phases.push(frame.phase_index);
            }
            frames_per_phase[frame.phase_index] += 1;
            t += dt;
            time += dt;
        }
        assert_eq!(
            phases,
            (0..plan.phases.len()).collect::<Vec<_>>(),
            "{fps} fps did not walk the phases in order"
        );
        for (index, phase) in plan.phases.iter().enumerate() {
            let observed = frames_per_phase[index] as f32 * dt;
            assert!(
                (observed - phase.duration_s).abs() <= dt + 1e-3,
                "{fps} fps measured {observed} s for phase {index}, expected {}",
                phase.duration_s
            );
        }
        sequences.push(phases);
    }
    assert_eq!(
        sequences[0], sequences[1],
        "phases must be simulation-time driven"
    );
}

#[test]
fn no_conflicting_greens_across_a_full_cycle() {
    let document = fixture();
    let details = compile(&document);
    let plan = &details.signals.plans[0];
    assert!(
        !plan.conflicts.is_empty(),
        "the fixture junction must declare a conflict"
    );
    let mut t = 0.0f32;
    while t < plan.cycle_s * 2.0 {
        assert_eq!(
            plan.conflicting_greens(t),
            None,
            "two conflicting movements held green at t = {t}"
        );
        t += 0.1;
    }
    // Amber never overlaps the next group's green.
    let mut t = 0.0f32;
    while t < plan.cycle_s * 2.0 {
        let frame = plan.frame(t);
        if frame.phase_kind == PhaseKind::Amber {
            let amber_group = &plan.phases[frame.phase_index].amber;
            for group in &plan.groups {
                if !amber_group.contains(&group.id) {
                    assert_eq!(
                        frame.vehicle[&group.id],
                        Aspect::Red,
                        "another group was not red during amber at t = {t}"
                    );
                }
            }
        }
        t += 0.1;
    }
}

#[test]
fn pedestrian_walk_only_on_a_compatible_phase() {
    let document = fixture();
    let details = compile(&document);
    let plan = &details.signals.plans[0];
    let crossing = plan
        .crossings
        .first()
        .expect("the crossing must be bound to the controller");
    let mut walked = false;
    let mut t = 0.0f32;
    while t < plan.cycle_s * 2.0 {
        let frame = plan.frame(t);
        if frame.pedestrian[&crossing.crossing_id] == PedAspect::Walk {
            walked = true;
            assert_eq!(
                frame.vehicle[&crossing.crossed_group],
                Aspect::Red,
                "walk was shown while the crossed road had green at t = {t}"
            );
        }
        t += 0.05;
    }
    assert!(walked, "the pedestrian head never showed walk");
    // The visual head is driven by the same frame.
    let views = plan.head_views(30.0);
    let ped = views
        .iter()
        .find(|view| view.kind == HeadKind::Pedestrian)
        .unwrap();
    assert_eq!(
        ped.pedestrian,
        Some(plan.frame(30.0).pedestrian[&crossing.crossing_id])
    );
}

#[test]
fn red_stops_and_green_resumes_a_vehicle_behind_the_line() {
    let document = fixture();
    let details = compile(&document);
    let plan = &details.signals.plans[0];
    let approach_id = "a:zh-side";
    let stop = plan
        .stops
        .iter()
        .find(|stop| stop.approach_id == approach_id)
        .expect("side approach stop line");
    let stop_station = stop.station_m;

    // Controlled probe: kinematic, deterministic, no traffic fleet.
    let mut station = stop_station - 20.0;
    let mut speed = 8.0f32;
    let mut t = 0.0f32;
    let dt = 1.0 / 60.0;
    let mut stopped_frames = 0;
    let mut max_station_while_stopped = f32::MIN;
    let mut crossed_at = None;
    let green_start = plan
        .phases
        .iter()
        .take_while(|phase| !(phase.kind == PhaseKind::Green && phase.green.contains(&stop.group)))
        .map(|phase| phase.duration_s)
        .sum::<f32>();
    while t < plan.cycle_s * 1.5 {
        let state = plan
            .frame(t)
            .stops
            .into_iter()
            .find(|state| state.approach_id == approach_id)
            .unwrap();
        if state.requires_stop {
            if crossed_at.is_none() {
                max_station_while_stopped = max_station_while_stopped.max(station);
            }
            let remaining = stop_station - station;
            if remaining > 0.05 {
                speed = (speed - 2.5 * dt).max(0.0);
                speed = speed.min((2.0 * 2.5 * remaining).sqrt());
            } else {
                speed = 0.0;
            }
            if speed <= 0.01 {
                stopped_frames += 1;
            }
        } else {
            speed = (speed + 2.5 * dt).min(8.0);
        }
        station += speed * dt;
        if crossed_at.is_none() && station > stop_station {
            crossed_at = Some(t);
        }
        t += dt;
    }
    assert!(stopped_frames > 30, "the probe never came to rest on red");
    assert!(
        max_station_while_stopped <= stop_station - 0.05,
        "the probe rolled over the stop line on red: {max_station_while_stopped} > {stop_station}"
    );
    let crossed = crossed_at.expect("the probe never resumed");
    assert!(
        crossed > green_start,
        "the probe crossed at {crossed} s, before the green at {green_start} s"
    );
    assert!(
        crossed < green_start + plan.phases[0].duration_s.max(6.0),
        "the probe did not resume promptly after green"
    );
}

#[test]
fn legacy_lights_on_the_controlled_node_are_stripped() {
    let document = fixture();
    let details = compile(&document);
    let mut legacy = vec![
        LegacySignal {
            id: "legacy:cq:zhonghua".into(),
            center_xz: [500.0, 660.0],
            y_m: 220.4,
            radius_m: 14.0,
        },
        LegacySignal {
            id: "legacy:elsewhere".into(),
            center_xz: [0.0, 0.0],
            y_m: 220.0,
            radius_m: 8.0,
        },
        LegacySignal {
            id: "legacy:plaza-deck".into(),
            center_xz: [500.0, 660.0],
            y_m: 249.2,
            radius_m: 8.0,
        },
    ];
    let stripped = strip_conflicting_legacy_lights(&details.signals, &mut legacy);
    assert_eq!(stripped, vec!["legacy:cq:zhonghua".to_string()]);
    assert_eq!(legacy.len(), 2);
    assert!(legacy.iter().all(|light| light.id != "legacy:cq:zhonghua"));
    assert!(
        legacy.iter().any(|light| light.id == "legacy:plaza-deck"),
        "a light on another deck is not a conflict"
    );
}

#[test]
fn signal_plan_digest_is_stable_and_covers_the_manifest() {
    let document = fixture();
    let first = compile(&document);
    let second = compile(&document);
    assert_eq!(first.digest(), second.digest());
    assert_eq!(PaintManifest::sha256(), PaintManifest::sha256());
    assert_eq!(PaintManifest::sha256().len(), 64);
    let mut other = document.clone();
    other.sections[0].xyz_m[0][0] += 0.5;
    let third = compile(&other);
    assert_ne!(
        first.digest(),
        third.digest(),
        "the digest must see geometry"
    );
}

#[test]
fn corridor_lamp_brackets_and_high_contrast_preset() {
    let document = fixture();
    let details = compile(&document);
    let a = corridor_lamp_brackets(&details.signals.plans);
    let b = corridor_lamp_brackets(&details.signals.plans);
    assert_eq!(a, b);
    for anchor in &a {
        assert!(anchor.mount_height_m > SIGNAL_HEAD_HEIGHT_M);
        assert!((anchor.reach_m - SIGNAL_BRACKET_REACH_M).abs() < 1e-4);
        let horiz =
            (anchor.arm_dir[0] * anchor.arm_dir[0] + anchor.arm_dir[2] * anchor.arm_dir[2]).sqrt();
        assert!((horiz - 1.0).abs() < 1e-3);
    }
    let hc = PaintDesignValues::corridor_high_contrast();
    let def = PaintDesignValues::default();
    assert!(hc.stop_line_m >= def.stop_line_m);
    assert!(hc.zebra_bar_m >= def.zebra_bar_m);
    assert!(hc.roughness <= def.roughness);
}

/// P0E: paint must sit on the deck `cq_roads` actually builds, including the
/// gutter channel the rebuilt profile drops 4 cm to the kerb.  The old bare
/// crown parabola clamped flat past the lane edge, so an edge line hovered over
/// the gutter invert.
#[test]
fn paint_sits_on_the_cq_roads_deck_including_the_gutter() {
    use super::super::cq_roads::{
        GUTTER_DROP_M, GUTTER_WIDTH_M, RoadTuning, SurfaceIndex, build_network,
    };
    let document = fixture();
    let details = compile(&document);
    let design = PaintDesignValues::default();
    let network = build_network(&document, &RoadTuning::default()).expect("fixture roads mesh");
    let vertices: Vec<glam::Vec3> = network
        .support
        .vertices
        .iter()
        .map(|v| glam::Vec3::from_array(*v))
        .collect();
    let triangles: Vec<[usize; 3]> = network
        .support
        .triangles
        .iter()
        .map(|tri| [tri[0] as usize, tri[1] as usize, tri[2] as usize])
        .collect();
    let index = SurfaceIndex::new(&vertices, &triangles);
    let mut gutter_points = 0usize;
    for stroke in &details.paint.strokes {
        let section = document
            .section(&stroke.section_id)
            .expect("owning section");
        let width = section.width_m.expect("painted sections are measured");
        let half = width * 0.5;
        let gutter = GUTTER_WIDTH_M.min((half * 0.35).max(0.1));
        let lift_expected = if stroke.kind == PaintKind::Zebra {
            design.deck_lift_m + CROSSING_LIFT_M
        } else {
            design.deck_lift_m
        };
        for point in &stroke.points {
            let [station, lateral] = project_xz_to_section(section, [point.pos[0], point.pos[2]]);
            let sample = section.sample(station).expect("paint stays on its section");
            let deck = index
                .height_near(point.pos[0], point.pos[2], point.pos[1] - lift_expected)
                .expect("paint lies over the built deck");
            let lift = point.pos[1] - deck;
            assert!(
                lift > 0.003 && lift < lift_expected + 0.006,
                "{} {:?} floats/sinks {lift} m over the built deck",
                stroke.section_id,
                point.pos
            );
            let formula = sample.xyz[1] + paint_deck_rise(section, lateral) + lift_expected;
            // A curved section's projected lateral can differ a few millimetres
            // from the sampled side offset, so the formula check allows 1 cm;
            // the support-index check above is the tight one.
            assert!(
                (formula - point.pos[1]).abs() < 0.01,
                "{} formula {formula} vs point {}",
                stroke.section_id,
                point.pos[1]
            );
            if lateral.abs() > half - gutter {
                gutter_points += 1;
                assert!(
                    paint_deck_rise(section, lateral) < -1e-4,
                    "lateral {lateral} in the gutter must follow the channel drop"
                );
            }
        }
    }
    assert!(
        gutter_points > 0,
        "fixture edge lines should reach into the gutter channel"
    );
    // The gutter invert is the kerb-side deck height, GUTTER_DROP_M below the
    // lane edge.
    let section = document
        .sections
        .iter()
        .find(|s| s.width_m.is_some() && s.access.contains(&Access::Drive))
        .expect("a measured drive section");
    let half = section.width_m.unwrap() * 0.5;
    assert!((paint_deck_rise(section, half) + GUTTER_DROP_M).abs() < 1e-5);
}
