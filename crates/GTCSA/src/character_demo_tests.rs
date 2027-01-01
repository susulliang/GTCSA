use super::*;

use super::*;

#[test]
fn every_contract_objective_is_reachable_from_the_gta_spawn() {
    use crate::map_hk_cyberpunk as hk;
    let spawn = hk::gta_spawn_point().expect("HK map exposes a GTA storefront spawn");
    for mission in MissionId::ALL {
        let objectives = mission.objectives();
        for stage in 0..objectives.len() as u32 {
            let id = gta_objective_anchor_id(mission, stage).unwrap_or_else(|| {
                panic!("{} objective {stage} has no anchor id", mission.title())
            });
            let anchor = hk::anchor_by_id(id).unwrap_or_else(|| {
                panic!(
                    "{} objective {stage} points at unknown anchor {id}",
                    mission.title()
                )
            });
            assert!(
                hk::inside_playable_bounds(anchor.pos),
                "{} objective {stage} ({id}) escapes PLAYABLE_BOUNDS",
                mission.title()
            );
            assert!(
                hk::gta_deck_is_reachable(anchor.pos, 0.20),
                "{} objective {stage} ({id}) at {:.2} m is on a deck the GTA spawn cannot reach",
                mission.title(),
                anchor.pos.y
            );
            let props: Vec<_> = hk::mission_props_for(id).collect();
            assert_eq!(
                props.len(),
                1,
                "{} objective {stage} ({id}) has no objective prop",
                mission.title()
            );
            let prop = hk::mission_prop_position(props[0]).expect("prop anchor resolves");
            assert!(
                prop.distance(anchor.pos) <= 2.5,
                "{} objective {stage} prop is not at its anchor",
                mission.title()
            );
            // Objective distances are measured from the GTA spawn, not from
            // the v0.2.0 CT plaza.
            let from_spawn = spawn.distance(anchor.pos);
            assert!(
                from_spawn <= 160.0,
                "{} objective {stage} ({id}) is {from_spawn:.1} m from the GTA spawn",
                mission.title()
            );
            let from_ct = Vec3::new(-0.8, 0.25, -42.0).distance(anchor.pos);
            assert!(
                (from_spawn - from_ct).abs() > 1.0,
                "{} objective {stage} still measures from the CT plaza",
                mission.title()
            );
        }
    }
}

#[test]
fn contract_guards_spawn_without_a_nearby_patrol() {
    let pending = gang_cohort_specs();
    // The player stands at the storefront spawn, far from every venue.
    let spawn = crate::map_hk_cyberpunk::gta_spawn_point().expect("GTA spawn");
    for mission in MissionId::ALL {
        let plan = plan_gta_patrols(&pending, &[], spawn, Some(mission));
        let spec = plan
            .spawn
            .iter()
            .map(|index| &pending[*index])
            .find(|spec| spec.mission == Some(mission))
            .unwrap_or_else(|| {
                panic!(
                    "{} accepted away from its venue got no patrol",
                    mission.title()
                )
            });
        let distance = Vec3::from(spec.pos).distance(spawn);
        assert!(
            distance > GTA_PATROL_SPAWN_RADIUS,
            "{} guard is only {distance:.1} m away; the test needs a far venue",
            mission.title()
        );

        // The rules must be able to pay the wipe for that cohort.
        let mut gta = crate::modes::GtaState::new();
        assert!(!gta.accept_mission(mission).is_empty());
        let cohort = gta.register_cohort_spec(spec);
        assert!(
            gta.apply_cohort_casualties(cohort, spec.size.max(1)),
            "{} cohort could not be wiped",
            mission.title()
        );
    }
}

#[test]
fn nearby_cap_replaces_the_farthest_patrol_deterministically() {
    let spec = |label: &'static str, z: f32| CohortSpec {
        faction: GangFaction::NeonDragons,
        anchor: 0,
        anchor_id: "mission_neon_dragon_entry",
        label,
        pos: [0.0, 0.2, z],
        size: 2,
        lieutenants: 0,
        mission: None,
    };
    let pending = vec![spec("NEAR", 5.0), spec("MID", 20.0)];
    // A full budget of four nearby patrol bodies already stands 15 m away.
    let active = vec![(
        7u32,
        CohortSpec {
            faction: GangFaction::KowloonChrome,
            anchor: 0,
            anchor_id: "mission_warehouse_contraband_crates",
            label: "OLD",
            pos: [0.0, 0.2, 15.0],
            size: 4,
            lieutenants: 0,
            mission: None,
        },
        4usize,
        Vec3::new(0.0, 0.2, 15.0),
    )];
    let player = Vec3::ZERO;

    let plan = plan_gta_patrols(&pending, &active, player, None);
    assert_eq!(
        plan,
        plan_gta_patrols(&pending, &active, player, None),
        "patrol activation must be deterministic"
    );
    assert_eq!(plan.dismiss, vec![7], "the farthest patrol steps aside");
    assert_eq!(
        plan.spawn,
        vec![0, 1],
        "both nearby patrols activate instead of one queueing forever"
    );

    // The contract's own guards are never dismissed for a queued patrol.
    let contract = vec![(
        9u32,
        CohortSpec {
            faction: GangFaction::NeonDragons,
            anchor: 0,
            anchor_id: "mission_neon_dragon_entry",
            label: "CONTRACT",
            pos: [0.0, 0.2, 15.0],
            size: 4,
            lieutenants: 0,
            mission: Some(MissionId::NeonShakedown),
        },
        4usize,
        Vec3::new(0.0, 0.2, 15.0),
    )];
    let guarded = plan_gta_patrols(&pending, &contract, player, Some(MissionId::NeonShakedown));
    assert!(
        guarded.dismiss.is_empty(),
        "the active contract's guards must never be retired"
    );
}

#[test]
fn rooftop_black_lotus_slot_hosts_silver_fox_and_bodyguards() {
    assert_eq!(
        gta_character_variant(
            GangFaction::BlackLotus,
            0,
            4,
            Some("mission_inspection_rooftop")
        ),
        GtaCharacterVariant::SilverFox
    );
    // The three bodyguard slots stay on the existing Black-Lotus rig.
    for member in 1..4 {
        assert_eq!(
            gta_character_variant(
                GangFaction::BlackLotus,
                member,
                4,
                Some("mission_inspection_rooftop")
            ),
            GtaCharacterVariant::FactionDefault
        );
    }
}

#[test]
fn neon_dragon_pool_fields_guard_and_runner_variants() {
    assert_eq!(
        gta_character_variant(GangFaction::NeonDragons, 1, 3, None),
        GtaCharacterVariant::TriadGuard
    );
    assert_eq!(
        gta_character_variant(GangFaction::NeonDragons, 2, 3, None),
        GtaCharacterVariant::CyberRunner
    );
    assert_eq!(
        gta_character_variant(GangFaction::NeonDragons, 0, 3, None),
        GtaCharacterVariant::FactionDefault
    );
}

#[test]
fn editor_hud_lines_wrap_to_the_panel() {
    let line = "a b c d e f g h i j k l m n o p";
    let chunks = wrap_editor_line(line, 10);
    assert!(chunks.len() > 1);
    assert!(chunks.iter().all(|chunk| chunk.chars().count() <= 10));
    assert_eq!(chunks.join(" "), line);
    assert_eq!(wrap_editor_line("short", 10), vec!["short".to_string()]);
}
