use super::*;

use super::*;
use crate::map_hk_cyberpunk as hk;
use crate::w4_ledger::{self, FacingRule, LedgerKind};

fn angle_gap(a: f32, b: f32) -> f32 {
    let two_pi = std::f32::consts::TAU;
    (a - b + std::f32::consts::PI).rem_euclid(two_pi) - std::f32::consts::PI
}

#[test]
fn ledger_v2_counts_every_kind_and_leaves_no_active_id_unresolved() {
    let audit = w4_ledger::audit();
    assert!(
        audit.unresolved.is_empty(),
        "unresolved ledger rows: {:#?}",
        audit.unresolved
    );

    let expected = [
        (LedgerKind::MissionStart, 4),
        (LedgerKind::MissionStage, 12),
        (LedgerKind::MissionFinish, 4),
        (LedgerKind::Marker, 14),
        (LedgerKind::InteractionVolume, 3),
        (LedgerKind::NpcSpawn, 4),
        (LedgerKind::CohortOrigin, 6),
        (LedgerKind::PatrolWaypoint, 41),
        (LedgerKind::CleanupBound, 6),
        (LedgerKind::ActiveMission, 4),
        (LedgerKind::SaveId, 1),
        (LedgerKind::EditorOverride, 1),
    ];
    for (kind, count) in expected {
        assert_eq!(audit.count(kind), count, "{} rows", kind.as_str());
    }
    assert_eq!(audit.total(), 100, "ledger v2 row total");
    assert_eq!(audit.deferred.len(), 2, "documented world-ledger defects");
}

#[test]
fn every_active_mission_starts_stages_and_finishes_on_its_own_deck() {
    for active in w4_ledger::ACTIVE_MISSIONS {
        let start = w4_ledger::MISSION_STARTS
            .iter()
            .find(|row| row.mission == active.mission)
            .expect("start row");
        assert!(
            w4_ledger::surface(start.surface_id).is_ok(),
            "{} start has no deck",
            active.id
        );
        for stage in 0..active.mission.objectives().len() as u32 {
            let row = w4_ledger::stage_row(active.mission, stage).expect("stage row");
            let anchor = hk::anchor_by_id(row.anchor_id).expect("stage anchor");
            // The row, its anchor and its deck agree, so the gate measures
            // the marker's own surface instead of a catalogue layer guess.
            assert!(
                (anchor.pos.y - w4_ledger::surface(row.surface_id).unwrap().deck_y).abs() <= 1.4,
                "{} stage {stage} sits off its declared deck",
                active.mission.title()
            );
        }
        let finish = w4_ledger::MISSION_FINISHES
            .iter()
            .find(|row| row.mission == active.mission)
            .expect("finish row");
        assert_eq!(finish.payout_total, active.mission.payout().total());
        assert_eq!(finish.payout_reputation, active.mission.payout().reputation);
    }
}

#[test]
fn rebind_records_are_exact_match_and_never_fall_back() {
    // Exact id only: no case folding, no trimming, no nearest-XZ lookup.
    for probe in [
        "mission_neon_dragon_cashier ",
        "MISSION_NEON_DRAGON_CASHIER",
        "mission_neon_dragon_cashie",
        "nearest:mission_neon_dragon_cashier",
    ] {
        assert!(
            w4_ledger::rebind(probe).is_err(),
            "{probe:?} must not resolve by proximity or normalisation"
        );
    }

    for record in w4_ledger::REBINDS {
        let resolved = w4_ledger::rebind(record.old_id)
            .unwrap_or_else(|err| panic!("{} must resolve: {err}", record.old_id));
        assert_ne!(
            resolved.pos,
            Vec3::ZERO,
            "{} rebind fell back to the world origin",
            record.old_id
        );
        assert_eq!(resolved.surface.id, record.surface_id);
        assert!(
            !resolved.approach_route.is_empty(),
            "{} lost its approach route",
            record.old_id
        );
        let anchor = hk::anchor_by_id(record.old_id).expect("rebind anchor");
        assert!(
            (anchor.pos - resolved.pos).length() <= 1e-3,
            "{} overlay drifted from its anchor",
            record.old_id
        );
        match record.facing_rule {
            FacingRule::FacesApproach => {
                let expected = w4_ledger::approach_facing(record, resolved.pos)
                    .expect("approach-facing record needs a route step it can face");
                assert!(
                    angle_gap(expected, resolved.facing_yaw).abs() <= 1e-3,
                    "{} facing {:.4} drifted from the approach {:.4}",
                    record.old_id,
                    resolved.facing_yaw,
                    expected
                );
            }
            FacingRule::FacesDestination => {
                let fixer = hk::fixer(record.old_id).expect("fixer anchor");
                let spawn = hk::gta_spawn_point().expect("GTA spawn");
                let facing = spawn - fixer.anchor.pos;
                let expected = facing.x.atan2(facing.z);
                assert!(
                    angle_gap(expected, resolved.facing_yaw).abs() <= 1e-3,
                    "{} facing {:.4} drifted from the spawner {:.4}",
                    record.old_id,
                    resolved.facing_yaw,
                    expected
                );
            }
        }
    }

    // A structurally valid record without a displacement rule is refused.
    let mut unauthored = w4_ledger::REBINDS[0];
    unauthored.displacement = w4_ledger::DisplacementRule::Unauthored;
    let err = w4_ledger::resolve_record(&unauthored)
        .expect_err("an unauthored displacement must be rejected");
    assert!(err.contains("displacement"), "unexpected error: {err}");

    // A record whose route names an id nobody owns is refused too.
    let mut broken_route = w4_ledger::REBINDS[0];
    broken_route.approach_route = &["wp_does_not_exist"];
    assert!(w4_ledger::resolve_record(&broken_route).is_err());
}

#[test]
fn standing_under_a_stacked_marker_completes_nothing_and_starts_no_dialogue() {
    // Stacked objective: the Neon Dragon cashier marker is on the upper
    // floor (3.55 m) directly above the ground floor deck (0.20 m).
    let cashier = hk::anchor_by_id("mission_neon_dragon_cashier").expect("cashier anchor");
    let under_cashier = Vec3::new(cashier.pos.x, 0.20, cashier.pos.z);
    assert!(
        (cashier.pos.y - under_cashier.y) >= 3.0,
        "the probe must stand on the deck below the marker"
    );
    assert!(
        hk::gta_deck_is_reachable(under_cashier, 0.20),
        "the ground floor probe must be a reachable deck"
    );
    // Legacy rule: a 3-D sphere around the marker already reaches here, so
    // this used to complete the objective from underneath the floor.
    assert!(
        under_cashier.distance(cashier.pos) <= 5.0,
        "the regression guard needs the legacy radius to reach the probe"
    );
    assert!(
        !w4_ledger::objective_reached(MissionId::NeonShakedown, 1, under_cashier),
        "standing directly under the cashier marker completed the objective"
    );
    assert!(
        w4_ledger::objective_reached(MissionId::NeonShakedown, 1, cashier.pos),
        "the marker must stay usable on its own deck"
    );

    // Stacked dialogue: Zero-Nine stands on the roof deck (18.10 m); the
    // L3 deck (16.25 m) directly beneath him is inside the old radius.
    let fixer_index = w4_ledger::NPC_SPAWNS
        .iter()
        .position(|row| row.npc_id == "fixer_zero_nine")
        .expect("zero-nine row");
    assert!(w4_ledger::fixer_row(fixer_index).unwrap().npc_id == "fixer_zero_nine");
    let zero_nine = hk::fixer("fixer_zero_nine").expect("zero-nine anchor");
    let under_fixer = Vec3::new(zero_nine.anchor.pos.x, 16.25, zero_nine.anchor.pos.z);
    assert!(
        hk::gta_deck_is_reachable(under_fixer, 0.20),
        "the L3 deck probe must be a reachable deck"
    );
    assert!(
        under_fixer.distance(zero_nine.anchor.pos) <= zero_nine.anchor.radius.max(3.0),
        "the regression guard needs the legacy radius to reach the probe"
    );
    assert!(
        !w4_ledger::fixer_reached(fixer_index, under_fixer),
        "standing directly under the rooftop fixer started dialogue"
    );
    assert!(
        w4_ledger::fixer_reached(fixer_index, zero_nine.anchor.pos),
        "the fixer must stay talkable on his own deck"
    );

    // Every other stacked pair in the ledger behaves the same way: a probe
    // on the lower deck never satisfies the upper row.
    for upper in w4_ledger::MARKERS {
        let Ok(deck) = w4_ledger::surface(upper.surface_id) else {
            panic!("{} has no deck", upper.id);
        };
        for lower in w4_ledger::SURFACES {
            if lower.deck_y + 2.0 > deck.deck_y {
                continue;
            }
            let probe = Vec3::new(deck.deck_y - 3.35, 0.0, 0.0);
            let row_pos = Vec3::new(probe.x, deck.deck_y, probe.z);
            if lower.id == deck.id {
                continue;
            }
            assert!(
                !w4_ledger::Gate::OBJECTIVE.admits(deck, row_pos, probe),
                "{} admits a player standing {:.2} m below it",
                upper.id,
                deck.deck_y - lower.deck_y
            );
        }
    }
}

#[test]
fn save_and_editor_rows_match_the_files_they_describe() {
    // Save id: the persisted profile keys are exactly the row's field list.
    let profile =
        serde_json::to_value(crate::modes::GtaProfile::default()).expect("profile serialises");
    let mut keys: Vec<&str> = profile
        .as_object()
        .expect("profile object")
        .keys()
        .map(String::as_str)
        .collect();
    let mut declared: Vec<&str> = w4_ledger::SAVE_IDS[0].fields.to_vec();
    keys.sort_unstable();
    declared.sort_unstable();
    assert_eq!(keys, declared, "save id fields drifted from GtaProfile");

    // Editor override: the committed file still applies that exact op.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/hk_downtown/editor_overrides.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{} unreadable: {err}", path.display()));
    let json: serde_json::Value = serde_json::from_str(&text).expect("override json");
    assert_eq!(
        json["base_layout_revision"].as_str(),
        Some(w4_ledger::EDITOR_OVERRIDES[0].layout_revision)
    );
    let ops = json["ops"].as_array().expect("ops array");
    let row = &w4_ledger::EDITOR_OVERRIDES[0];
    let op = ops
        .iter()
        .find(|op| op["id"].as_str() == Some(row.id))
        .unwrap_or_else(|| panic!("editor op {} is gone", row.id));
    assert_eq!(op["op"].as_str(), Some(row.op));
    assert_eq!(op["kind"].as_str(), Some(row.kind));
    assert_eq!(op["archetype"].as_str(), Some(row.archetype));
    let pos = op["pos"].as_array().expect("op pos");
    for (index, expected) in [row.pos.x, row.pos.y, row.pos.z].into_iter().enumerate() {
        let stored = pos[index].as_f64().expect("op pos component");
        assert!(
            (stored - f64::from(expected)).abs() <= 1e-4,
            "editor pos[{index}] is {stored}, ledger says {expected}"
        );
    }
}

#[test]
fn compiled_id_hook_binds_every_ledger_city_id() {
    let hook = w4_ledger::compiled_hook();
    println!(
        "[w4] hook stages_ok={} patrol={}/{} mission={} editor={} catalogue_only={} layout={} unresolved={}",
        hook.stages_ok,
        hook.patrol_resolved,
        w4_ledger::PATROL_WAYPOINTS.len(),
        hook.mission_resolved,
        hook.editor_resolved,
        hook.catalogue_only,
        hook.layout_revision,
        hook.unresolved.len()
    );
    assert!(
        hook.stages_ok,
        "an imported stage failed: {:#?}",
        hook.unresolved
    );
    assert!(
        hook.unresolved.is_empty(),
        "unresolved compiled bindings: {:#?}",
        hook.unresolved
    );
    assert_eq!(
        hook.patrol_resolved,
        w4_ledger::PATROL_WAYPOINTS.len(),
        "every patrol waypoint must resolve through the imported graph"
    );
    assert!(
        hook.mission_resolved >= 9,
        "only {} mission anchors resolved through the imported table",
        hook.mission_resolved
    );
    assert_eq!(hook.editor_resolved, 1, "the saved editor op must resolve");
    assert_eq!(
        hook.layout_revision,
        w4_ledger::EDITOR_OVERRIDES[0].layout_revision,
        "the imported layout revision must match the ledger's override"
    );
    // `cash_route_*` / `fixer_*` / `event_*` are v0.2.2 catalogue anchors,
    // not city-chain ids: counted, never invented as compiled ones.
    assert!(hook.catalogue_only > 0);
    assert!(hook.ok());
}

#[test]
fn deferred_world_ledger_targets_stay_documented_and_unused() {
    use crate::city_chunks::district_plan::{MigrationStatus, compile};

    let world = compile();
    let known: std::collections::HashSet<&str> =
        world.ledger.iter().map(|row| row.id.as_str()).collect();
    let dangling: Vec<&str> = world
        .ledger
        .iter()
        .filter(|row| row.status != MigrationStatus::Retired)
        .filter_map(|row| row.target.as_deref())
        .filter(|target| !known.contains(target))
        .collect();
    for target in &dangling {
        assert!(
            w4_ledger::DEFERRED_LEDGER_TARGETS
                .iter()
                .any(|(id, _)| id == target),
            "undocumented dangling world-ledger target {target}"
        );
    }
    // None of the deferred ids is an active binding of ledger v2.
    for (target, _) in w4_ledger::DEFERRED_LEDGER_TARGETS {
        assert!(
            w4_ledger::rows()
                .iter()
                .all(|row| row.anchor_id != Some(target)),
            "deferred id {target} is used by an active ledger row"
        );
    }
}
