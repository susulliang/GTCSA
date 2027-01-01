use super::*;

use super::*;
use crate::modes::HeatTier;
use crate::modes::{EscapeZone, GtaEvent, GtaState};
use crate::police_response::{
    GTA_POLICE_CHALLENGE_RANGE_M, GTA_POLICE_SAME_LEVEL_M, PoliceContactEvent, PoliceContactInput,
    PoliceEncounter,
};

const DT: f32 = 1.0 / 128.0;

/// A compliant one-star contact: the officer walks in from 12 m to 3 m at
/// 1.5 m/s, so the challenge opens at ~3.3 s (inside the 6 s heat grace) and
/// the 4 s window straddles the grace expiry — the case that used to stand
/// down mid-challenge.
#[test]
fn compliant_one_star_player_is_arrested_once_and_respawned_once() {
    let mut gta = GtaState::new();
    gta.wanted.set_stars(1);
    assert_eq!(gta.wanted.stars(), 1, "the fixture must start at 1 star");
    assert_eq!(gta.wanted.tier(), HeatTier::PatrolInvestigate);
    assert_eq!(gta.wanted.heat, 10.0);

    let player = LocalPlayer::new(Vec3::new(0.0, 0.1, -14.0));
    let (hp_before, armor_before) = (player.hp, player.armor);
    let player_pos = player.controller.pos;

    let mut encounter = PoliceEncounter::new(7, 3);
    let mut challenges = 0u32;
    let mut arrests = 0u32;
    // The app's only `gta_safe_respawn` call site is the `Arrested` arm, so
    // counting the events the host acts on counts the respawns.
    let mut respawns = 0u32;

    for tick in 0..(128 * 12) {
        let t = tick as f32 * DT;
        let officer_pos = player_pos + Vec3::Z * (12.0 - 1.5 * t).max(3.0);

        // The host rules tick: `GtaState::tick` is what `step_gta_rules`
        // calls, so this is the real decay path, floor included.
        let events = gta.tick(DT, EscapeZone::Street);
        assert!(
            !events.contains(&GtaEvent::HeatCleared),
            "heat escaped at t={t:.2}s while the challenge was live"
        );

        let input = PoliceContactInput {
            dt: DT,
            player_pos: player_pos.to_array(),
            officer_pos: officer_pos.to_array(),
            line_of_sight: true,
            aiming_at_officer: false,
            fired_at_officer: false,
            tier: gta.wanted.tier(),
            stars: gta.wanted.stars(),
            arrived: true,
        };
        let step = encounter.step(&input);
        if step.challenge.is_some() {
            challenges += 1;
        }
        match step.event {
            Some(PoliceContactEvent::Arrested { unit_id }) => {
                assert_eq!(unit_id, 7);
                arrests += 1;
                let cleared = gta.on_arrest();
                assert!(cleared.contains(&GtaEvent::HeatCleared));
                respawns += 1;
            }
            Some(PoliceContactEvent::StoodDown) => {
                panic!("stood down at t={t:.2}s instead of arresting a compliant player")
            }
            Some(PoliceContactEvent::Cancelled(reason)) => {
                panic!("cancelled at t={t:.2}s: {reason:?}")
            }
            Some(PoliceContactEvent::Challenged) | None => {}
        }

        // The host hold, using the same helper the app calls each step.
        gta.wanted.held_floor = police_heat_floor(
            step.phase,
            true,
            player_pos.distance(officer_pos) <= GTA_POLICE_CHALLENGE_RANGE_M,
            (player_pos.y - officer_pos.y).abs() <= GTA_POLICE_SAME_LEVEL_M,
            true,
            gta.wanted.stars(),
        );
    }

    assert_eq!(challenges, 1, "the challenge line plays once");
    assert_eq!(arrests, 1, "exactly one arrest");
    assert_eq!(encounter.arrests(), 1);
    assert_eq!(respawns, 1, "the arrest respawns exactly once");
    assert_eq!(gta.wanted.heat, 0.0, "the arrest clears the meter");
    assert_eq!(gta.wanted.stars(), 0);
    assert_eq!(
        gta.wanted.held_floor, None,
        "the hold dies with the contact"
    );
    assert_eq!(player.hp, hp_before, "a compliant player takes no damage");
    assert_eq!(player.armor, armor_before);
}

/// The hold must not outlive compliance: an aim/fire break hands the meter
/// back to normal decay on the same step.
#[test]
fn aiming_or_firing_releases_the_heat_hold() {
    use crate::police_response::PoliceContactPhase;
    let in_contact = |compliant: bool| {
        police_heat_floor(
            PoliceContactPhase::Challenge,
            compliant,
            true,
            true,
            true,
            1,
        )
    };
    assert_eq!(in_contact(true), Some(10.0));
    assert_eq!(in_contact(false), None);
    // Fleeing, wrong deck and broken sight all release it too.
    assert_eq!(
        police_heat_floor(PoliceContactPhase::Pursuit, true, true, true, true, 1),
        None
    );
    assert_eq!(
        police_heat_floor(PoliceContactPhase::Challenge, true, false, true, true, 1),
        None
    );
    assert_eq!(
        police_heat_floor(PoliceContactPhase::Challenge, true, true, false, true, 1),
        None
    );
    assert_eq!(
        police_heat_floor(PoliceContactPhase::Challenge, true, true, true, false, 1),
        None
    );
    // A cleared meter is never pinned back up.
    assert_eq!(
        police_heat_floor(PoliceContactPhase::Challenge, true, true, true, true, 0),
        None
    );
    // Two stars is still the investigate tier; the floor follows the tier.
    assert_eq!(
        police_heat_floor(PoliceContactPhase::Challenge, true, true, true, true, 2),
        Some(30.0)
    );
}
