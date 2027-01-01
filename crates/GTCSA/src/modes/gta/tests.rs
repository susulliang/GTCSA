use super::*;

use super::*;

#[test]
fn heat_escalates_through_patrol_swat_and_exo_tiers() {
    let mut heat = WantedHeat::default();
    assert_eq!(heat.stars(), 0);
    assert_eq!(heat.tier(), HeatTier::Clear);
    assert!(heat.tier().units().is_empty());

    // W1: one witnessed discharge is deliberately below the first star.
    let report = heat.report_discharge(true);
    assert!(report.credited);
    assert!(!report.change.escalated());
    assert_eq!(heat.stars(), 0);
    assert_eq!(heat.heat, GTA_GUNFIRE_HEAT);

    // The robbery alarm is still a high-severity escalation (30 => 2 stars).
    let change = heat.report_crime(HeatCrime::RobberyAlarm);
    assert_eq!(change.stars_before, 0);
    assert_eq!(change.stars_after, 2);
    assert!(change.escalated());
    assert_eq!(heat.tier(), HeatTier::PatrolInvestigate);
    assert_eq!(
        heat.tier().units(),
        &[ResponseUnit::FootPatrol, ResponseUnit::PatrolCar]
    );

    // A downed officer pushes the meter into the exo tier.
    let change = heat.report_crime(HeatCrime::OfficerDown);
    assert!(change.escalated());
    assert_eq!(heat.tier(), HeatTier::ExoResponse);
    assert_eq!(heat.tier().armored_exos(), 1);
    assert_eq!(heat.tier().rooftop_snipers(), 2);
    assert!(heat.tier().uses_flashbangs());
    assert!(!heat.tier().units().is_empty());

    // Cyber-SWAT sits between patrols and exos.
    assert_eq!(HeatTier::from_stars(3), HeatTier::CyberSwat);
    assert!(
        HeatTier::from_stars(3)
            .units()
            .contains(&ResponseUnit::SmokeGrenade)
    );
    assert!(
        HeatTier::from_stars(3)
            .units()
            .contains(&ResponseUnit::Flashbang)
    );
    assert!(HeatTier::from_stars(3).uses_flashbangs());

    // Heat is capped at five stars.
    heat.report_crime(HeatCrime::OfficerDown);
    assert_eq!(heat.stars(), GTA_MAX_HEAT_STARS);
    assert_eq!(heat.heat, GTA_MAX_HEAT);
    assert_eq!(heat.tier(), HeatTier::ExoResponse);
}

#[test]
fn heat_decays_after_the_grace_window_and_escapes_faster_when_hidden() {
    assert_eq!(EscapeZone::default(), EscapeZone::Street);
    assert!(!EscapeZone::Street.breaks_line_of_sight());
    assert!(EscapeZone::MidLevelsAlley.breaks_line_of_sight());
    assert!(EscapeZone::MtrTunnel.breaks_line_of_sight());
    assert!(EscapeZone::MtrTunnel.concealment() > EscapeZone::MidLevelsAlley.concealment());
    assert!(EscapeZone::MidLevelsAlley.concealment() > EscapeZone::Street.concealment());

    let mut street = WantedHeat::default();
    street.report_crime(HeatCrime::RobberyAlarm);
    assert_eq!(street.stars(), 2);
    let mut alley = street.clone();

    // Heat is held for the whole grace window.
    street.tick(GTA_HEAT_GRACE_SECS - 1.0, EscapeZone::Street);
    alley.tick(GTA_HEAT_GRACE_SECS - 1.0, EscapeZone::Street);
    assert_eq!(street.heat, 30.0);
    assert_eq!(street.stars(), 2);
    assert_eq!(street, alley);

    // Both zones have cooled down; only the zone changes the rate.
    street.tick(1.0, EscapeZone::Street);
    alley.tick(1.0, EscapeZone::Street);
    assert_eq!(street, alley);
    let before = street.heat;
    street.tick(1.0, EscapeZone::Street);
    alley.tick(1.0, EscapeZone::MidLevelsAlley);
    assert!(street.heat < before);
    assert!(alley.heat < street.heat);
    assert_eq!(street.stars(), 1);
    assert_eq!(alley.stars(), 1);

    // MTR tunnels break line of sight long enough to escape completely.
    let mut mtr = alley.clone();
    let change = mtr.tick(60.0, EscapeZone::MtrTunnel);
    assert!(change.escaped);
    assert_eq!(mtr.stars(), 0);
    assert_eq!(mtr.heat, 0.0);
    assert_eq!(mtr.tier(), HeatTier::Clear);
}

#[test]
fn held_floor_stalls_decay_at_the_pinned_tier_until_it_is_released() {
    // One star is exactly the first threshold, so any decay at all clears it.
    let mut heat = WantedHeat::default();
    heat.set_stars(1);
    assert_eq!(heat.heat, GTA_HEAT_STAR_THRESHOLDS[0]);
    heat.held_floor = Some(GTA_HEAT_STAR_THRESHOLDS[0]);
    let change = heat.tick(GTA_HEAT_GRACE_SECS + 4.0, EscapeZone::Street);
    assert!(!change.escaped, "a pinned floor must not report an escape");
    assert_eq!(change.stars_before, 1);
    assert_eq!(change.stars_after, 1);
    assert_eq!(heat.heat, GTA_HEAT_STAR_THRESHOLDS[0]);
    assert_eq!(heat.stars(), 1);

    // Releasing the hold hands the meter straight back to normal decay.
    heat.held_floor = None;
    let change = heat.tick(6.0, EscapeZone::Street);
    assert!(heat.heat < GTA_HEAT_STAR_THRESHOLDS[0]);
    assert!(change.escaped);
    assert_eq!(heat.stars(), 0);

    // An arrest/bribe drops the hold so a respawn never inherits it.
    let mut arrested = WantedHeat::default();
    arrested.set_stars(2);
    arrested.held_floor = Some(GTA_HEAT_STAR_THRESHOLDS[0]);
    arrested.clear_heat();
    assert_eq!(arrested.held_floor, None);
    arrested.held_floor = Some(GTA_HEAT_STAR_THRESHOLDS[0]);
    arrested.bribe();
    assert_eq!(arrested.held_floor, None);
}

#[test]
fn suppressed_shots_report_no_heat_while_loud_ones_still_do() {
    // QA repro: `main.rs` reports every discharge through the rules, so a
    // suppressor (which only lowers cue volume and AI hearing) used to raise
    // wanted heat. The GTA sandbox loadout ships no suppressor, so the branch
    // is only reachable from rules — hence this test.
    let mut city = GtaState::new();
    for _ in 0..16 {
        assert!(city.on_gunshot_observed(false, 1).is_empty());
    }
    assert_eq!(
        city.wanted.heat, 0.0,
        "a suppressed shot is not a public report"
    );
    assert_eq!(city.wanted.stars(), 0);

    // The same discharge fired loud still credits one low-impact report.
    assert!(city.on_gunshot().is_empty(), "one report is not a star yet");
    assert_eq!(city.wanted.heat, GTA_GUNFIRE_HEAT);
    assert_eq!(city.wanted.stars(), 0);
}

#[test]
fn three_isolated_gunshots_do_not_raise_a_star() {
    // The plan's tuning fixture: three discharges inside 200 ms are one
    // low-impact report, never three.
    assert_eq!(stars_after_public_shots(&[0.0, 0.1, 0.2]), 0);
    let (heat, stars) = heat_after_public_shots(&[0.0, 0.1, 0.2]);
    assert_eq!(heat, GTA_GUNFIRE_HEAT);
    assert_eq!(stars, 0);

    // Three shots even a second apart stay below the first threshold.
    assert_eq!(stars_after_public_shots(&[0.0, 1.0, 2.0]), 0);
    assert_eq!(stars_after_public_shots(&[0.0, 1.0, 2.0, 3.0]), 0);

    // The host-level hook agrees without any tick in between.
    let mut city = GtaState::new();
    for _ in 0..3 {
        assert!(city.on_gunshot().is_empty());
    }
    assert_eq!(city.wanted.stars(), 0);
    assert_eq!(
        city.wanted.heat, GTA_GUNFIRE_HEAT,
        "pellet/witness spam banked"
    );
}

#[test]
fn sustained_public_gunfire_eventually_raises_heat() {
    // One credit per simulation second: star 1 at 4 s, star 2 at 14 s.
    let per_second: Vec<f32> = (0..=14).map(|t| t as f32).collect();
    assert_eq!(stars_after_public_shots(&per_second[..3]), 0);
    assert_eq!(stars_after_public_shots(&per_second[..5]), 1);
    assert_eq!(stars_after_public_shots(&per_second[..14]), 1);
    assert_eq!(stars_after_public_shots(&per_second), 2);
    assert_eq!(heat_after_public_shots(&per_second).0, 30.0);

    // The tier follows the slow pace: patrol response, not SWAT, at 14 s.
    let mut city = GtaState::new();
    let mut first_dispatch: Option<(i32, GtaEvent)> = None;
    for second in 0..=14 {
        if second > 0 {
            city.tick(1.0, EscapeZone::Street);
        }
        if let Some(event) = city.on_gunshot().into_iter().next() {
            first_dispatch.get_or_insert((second, event));
        }
    }
    let (at, event) = first_dispatch.expect("sustained fire raises heat");
    assert_eq!(at, 4, "first star lands at ~4 s of public fire");
    assert!(matches!(
        event,
        GtaEvent::HeatEscalated {
            stars: 1,
            tier: HeatTier::PatrolInvestigate,
        }
    ));
    assert_eq!(city.wanted.stars(), 2);
}

#[test]
fn gunfire_gate_is_fixed_step_not_render_rate() {
    // The same five public discharges, replayed at 128 Hz and at 32 Hz of
    // simulation ticks, must produce the same heat and the same star count:
    // the gate is simulation time, not frames.
    let mut fast = WantedHeat::default();
    for i in 0..(5 * 128) {
        fast.tick(1.0 / 128.0, EscapeZone::Street);
        if i % 128 == 0 {
            fast.report_discharge(true);
        }
    }
    let mut slow = WantedHeat::default();
    for i in 0..(5 * 32) {
        slow.tick(1.0 / 32.0, EscapeZone::Street);
        if i % 32 == 0 {
            slow.report_discharge(true);
        }
    }
    assert!((fast.heat - slow.heat).abs() < 1e-3, "{fast:?} vs {slow:?}");
    assert_eq!(fast.stars(), slow.stars());
    assert_eq!(fast.stars(), 1);
}

#[test]
fn gunfire_heat_is_never_per_pellet_or_per_witness() {
    assert_eq!(heat_from_one_discharge(8), heat_from_one_discharge(1));
    assert_eq!(heat_from_one_discharge(1), GTA_GUNFIRE_HEAT);
    assert_eq!(heat_from_one_discharge(0), 0.0);

    let mut city = GtaState::new();
    // A shotgun spread is one discharge, and a crowd of witnesses is still
    // one report: the honour guard cannot stack the same second.
    assert!(city.on_gunshot_observed(true, 8).is_empty());
    for _ in 0..6 {
        assert!(city.on_gunshot_observed(true, 8).is_empty());
    }
    assert_eq!(city.wanted.heat, GTA_GUNFIRE_HEAT);
}

#[test]
fn officer_down_and_robbery_alarm_escalate_as_designed() {
    let mut alarm = GtaState::new();
    let events = alarm.on_robbery_alarm();
    assert!(
        matches!(
            events.first(),
            Some(GtaEvent::HeatEscalated { stars: 2, .. })
        ),
        "{events:?}"
    );
    assert_eq!(alarm.wanted.tier(), HeatTier::PatrolInvestigate);

    let mut officer = GtaState::new();
    let events = officer.on_officer_down();
    assert!(
        matches!(
            events.first(),
            Some(GtaEvent::HeatEscalated { stars: 2, .. })
        ),
        "{events:?}"
    );
    assert_eq!(officer.wanted.heat, HeatCrime::OfficerDown.heat());

    // Mission-defined opening heat still lands on its own (a contract is a
    // robbery alarm, not ordinary gunfire).
    let mut mission = GtaState::new();
    let events = mission.accept_mission(MissionId::CanalCourier);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, GtaEvent::HeatEscalated { stars: 2, .. }))
    );
    assert_eq!(mission.wanted.stars(), 2);

    // None of these are affected by the gunfire gate: two high-severity
    // crimes in quick succession still add their full weight.
    let before = officer.wanted.heat;
    officer.on_officer_down();
    assert_eq!(officer.wanted.heat, (before + 45.0).min(GTA_MAX_HEAT));
}

#[test]
fn hidden_or_suppressed_discharges_do_not_report() {
    // Documented witness fallback: the open street reports, the MTR tunnels
    // and elevated alleys break line of sight and do not.
    assert!(witnesses_at(EscapeZone::Street));
    assert!(!witnesses_at(EscapeZone::MidLevelsAlley));
    assert!(!witnesses_at(EscapeZone::MtrTunnel));

    let mut hidden = GtaState::new();
    hidden.tick(1.0, EscapeZone::MtrTunnel);
    for _ in 0..5 {
        hidden.tick(1.0, EscapeZone::MtrTunnel);
        assert!(hidden.on_gunshot().is_empty());
    }
    assert_eq!(hidden.wanted.heat, 0.0, "underground shots report nobody");

    // A bribe window freezes the meter and must not bank reports; once it
    // lapses the next discharge is worth one credit, not seven.
    let mut city = GtaState::new();
    city.wanted.bribe();
    for _ in 0..5 {
        city.tick(1.0, EscapeZone::Street);
        if !city.wanted.is_suppressed() {
            break;
        }
        assert!(city.on_gunshot().is_empty());
    }
    city.tick(GTA_BRIBE_SUPPRESS_SECS, EscapeZone::Street);
    assert!(!city.wanted.is_suppressed());
    assert!(city.on_gunshot().is_empty());
    assert_eq!(city.wanted.heat, GTA_GUNFIRE_HEAT);
}

#[test]
fn isolated_gunfire_decays_back_to_clear() {
    let mut city = GtaState::new();
    for _ in 0..5 {
        city.on_gunshot();
        city.tick(1.0, EscapeZone::Street);
    }
    assert_eq!(city.wanted.stars(), 1);
    // The grace window holds the meter, then it cools to clear.
    let mut cleared = false;
    for _ in 0..60 {
        cleared |= city
            .tick(1.0, EscapeZone::Street)
            .contains(&GtaEvent::HeatCleared);
    }
    assert!(cleared);
    assert_eq!(city.wanted.stars(), 0);
    // The gate re-arms: a fresh streak starts from one credit again.
    city.tick(1.0, EscapeZone::Street);
    city.on_gunshot();
    assert_eq!(city.wanted.heat, GTA_GUNFIRE_HEAT);
}

#[test]
fn arrest_clears_wanted_heat_without_touching_the_wallet() {
    let mut city = GtaState::new();
    city.cash = 4_200;
    city.on_robbery_alarm();
    assert!(city.wanted.stars() >= 2);
    let events = city.on_arrest();
    assert_eq!(events, vec![GtaEvent::HeatCleared]);
    assert_eq!(city.wanted.stars(), 0);
    assert_eq!(city.wanted.heat, 0.0);
    assert_eq!(city.cash, 4_200, "an arrest never takes cash");
    // Idempotent: a second arrest on a clear meter is a no-op (the host
    // therefore performs the safe respawn once, in the first handler).
    assert!(city.on_arrest().is_empty());
}

#[test]
fn bribe_terminal_clears_heat_and_suppresses_new_crimes() {
    let mut city = GtaState::new();
    city.cash = 20_000;
    let terminal = city.register_prop(RobberyPropKind::BribeTerminal, 2, 0);
    for _ in 0..3 {
        city.on_robbery_alarm();
    }
    let stars = city.wanted.stars();
    assert!(stars >= 2);
    let cost = city.bribe_cost();
    assert_eq!(cost, GTA_BRIBE_COST_PER_STAR * i32::from(stars));

    let cash_before = city.cash;
    let receipt = city.use_bribe_terminal(terminal).expect("bribe succeeds");
    assert_eq!(receipt.stars_cleared, stars);
    assert_eq!(receipt.cost, cost);
    assert_eq!(receipt.suppress_secs, GTA_BRIBE_SUPPRESS_SECS as u32);
    assert_eq!(city.cash, cash_before - receipt.cost);
    assert_eq!(city.wanted.stars(), 0);
    assert_eq!(city.wanted.heat, 0.0);
    assert!(city.wanted.is_suppressed());
    assert_eq!(city.bribes_paid, 1);

    // Suppression keeps fresh crimes from adding a single star.
    assert!(city.on_gunshot().is_empty());
    assert_eq!(city.wanted.stars(), 0);

    // Once the window lapses the meter responds again, at the new
    // low-impact gunfire rate (W1).
    city.tick(GTA_BRIBE_SUPPRESS_SECS + 1.0, EscapeZone::Street);
    assert!(!city.wanted.is_suppressed());
    assert!(city.on_gunshot().is_empty());
    assert_eq!(city.wanted.heat, GTA_GUNFIRE_HEAT);
    assert_eq!(city.wanted.stars(), 0);
    // Sustained public fire still escalates deliberately: the fifth credit
    // lands one star at ~4 s of simulation time.
    let mut escalated = None;
    for _ in 0..4 {
        city.tick(1.0, EscapeZone::Street);
        if let Some(event) = city.on_gunshot().into_iter().next() {
            escalated = Some(event);
        }
    }
    assert_eq!(
        escalated,
        Some(GtaEvent::HeatEscalated {
            tier: HeatTier::PatrolInvestigate,
            stars: 1,
        })
    );
    assert_eq!(city.wanted.stars(), 1);

    // Wrong props and empty wallets are rejected without charging.
    let register = city.register_prop(RobberyPropKind::Register, 3, 900);
    assert_eq!(
        city.use_bribe_terminal(register),
        Err(BribeError::WrongKind)
    );
    assert_eq!(city.use_bribe_terminal(999), Err(BribeError::UnknownProp));
    let cash = city.cash;
    city.cash = 0;
    for _ in 0..5 {
        city.on_robbery_alarm();
    }
    assert!(matches!(
        city.use_bribe_terminal(terminal),
        Err(BribeError::InsufficientFunds { .. })
    ));
    assert_eq!(city.cash, 0);
    city.cash = cash;
    assert_eq!(
        city.use_bribe_terminal(register),
        Err(BribeError::WrongKind)
    );
}

#[test]
fn mission_walks_offered_active_and_completed_phases() {
    let mut city = GtaState::new();
    let mission = city.offer_mission(MissionId::NeonShakedown).expect("offer");
    assert_eq!(mission.phase, MissionPhase::Offered);
    assert_eq!(mission.fixer, FixerId::AuntieMei);
    assert_eq!(mission.objective, 0);
    assert_eq!(mission.objective_label(), "FIND THE STALL RUNNER");
    assert_eq!(mission.objective_count(), 3);
    assert_eq!(city.phase(), GtaPhase::FreeRoam);
    // An offered contract is not live, so progress is ignored.
    assert!(city.advance_mission(1.0).is_empty());

    let events = city.accept_mission(MissionId::NeonShakedown);
    assert!(matches!(
        events.first(),
        Some(GtaEvent::MissionStarted {
            id: MissionId::NeonShakedown,
            fixer: FixerId::AuntieMei
        })
    ));
    assert_eq!(city.phase(), GtaPhase::Contract);
    assert_eq!(
        city.active_mission().map(|m| m.id),
        Some(MissionId::NeonShakedown)
    );
    assert_eq!(city.active_mission().map(|m| m.objective), Some(0));

    assert!(city.advance_mission(0.4).is_empty());
    assert_eq!(city.active_mission().map(|m| m.progress), Some(0.4));
    let events = city.advance_mission(0.6);
    assert_eq!(
        events,
        vec![GtaEvent::MissionObjective {
            id: MissionId::NeonShakedown,
            objective: 1,
            label: "COLLECT THE TRIBUTE",
        }]
    );
    assert_eq!(city.active_mission().map(|m| m.objective), Some(1));
    assert_eq!(city.active_mission().map(|m| m.progress), Some(0.0));

    assert_eq!(city.advance_mission(1.0).len(), 1);
    let events = city.advance_mission(1.0);
    assert_eq!(
        events,
        vec![GtaEvent::MissionCompleted {
            id: MissionId::NeonShakedown,
            payout: MissionId::NeonShakedown.payout(),
        }]
    );
    assert_eq!(city.phase(), GtaPhase::FreeRoam);
    assert_eq!(city.missions_completed, 1);
    assert_eq!(
        city.mission.as_ref().map(|m| m.phase),
        Some(MissionPhase::Completed)
    );

    // A finished contract can be replaced, and an offered one dropped.
    assert!(city.offer_mission(MissionId::CanalCourier).is_some());
    assert_eq!(
        city.mission.as_ref().map(|mission| mission.phase),
        Some(MissionPhase::Offered)
    );
    city.clear_mission();
    assert!(city.mission.is_none());

    city.accept_mission(MissionId::HarbourHaul);
    assert_eq!(
        city.fail_mission(),
        vec![GtaEvent::MissionFailed {
            id: MissionId::HarbourHaul
        }]
    );
    assert_eq!(city.phase(), GtaPhase::FreeRoam);
    assert!(city.advance_mission(1.0).is_empty());
}

#[test]
fn mission_payout_splits_between_wallet_and_safehouse_stash() {
    let totals = [2_400, 3_200, 4_600, 3_800];
    for (mission, total) in MissionId::ALL.iter().zip(totals) {
        let payout = mission.payout();
        assert_eq!(payout.total(), total);
        assert_eq!(payout.stash, total * GTA_STASH_SPLIT_PERCENT / 100);
        assert_eq!(payout.cash, total - payout.stash);
        assert_eq!(payout.cash + payout.stash, total);
        assert!(payout.reputation > 0);
    }

    let mut city = GtaState::new();
    let wallet = city.cash;
    let stash = city.stash.credits;
    let reputation = city.reputation;
    let id = MissionId::DataCathedral;
    city.accept_mission(id);
    for _ in 0..id.objectives().len() {
        city.advance_mission(1.0);
    }
    let payout = id.payout();
    assert_eq!(city.cash, wallet + payout.cash);
    assert_eq!(city.stash.credits, stash + payout.stash);
    assert_eq!(city.reputation, reputation + payout.reputation);
    assert_eq!(city.missions_completed, 1);
    assert_eq!(city.snapshot().stash_credits, city.stash.credits);

    // The safehouse stash flushes through the persistence seam.
    let mut store = MemoryGtaStash::default();
    city.sync_stash(&mut store).expect("stash flush");
    assert_eq!(store.load().credits, city.stash.credits);
}

#[test]
fn street_events_fire_every_eight_minutes_and_expire_after_ninety_seconds() {
    let mut city = GtaState::new();
    assert_eq!(city.schedule.next_in, GTA_STREET_EVENT_INTERVAL_SECS);
    assert_eq!(city.schedule.kind_for(0), StreetEventKind::TurfWar);
    assert_eq!(city.schedule.kind_for(1), StreetEventKind::VipCashDrop);

    let events = city.tick(GTA_STREET_EVENT_INTERVAL_SECS - 1.0, EscapeZone::Street);
    assert!(events.is_empty());
    assert_eq!(city.active_events().count(), 0);

    let events = city.tick(1.0, EscapeZone::Street);
    assert_eq!(
        events,
        vec![GtaEvent::StreetEventStarted {
            kind: StreetEventKind::TurfWar,
            anchor: 0,
        }]
    );
    let event = city.active_events().next().expect("turf war live");
    assert_eq!(event.kind, StreetEventKind::TurfWar);
    assert_eq!(event.anchor, 0);
    assert_eq!(event.time_left, GTA_STREET_EVENT_DURATION_SECS);
    assert_eq!(event.reward, StreetEventKind::TurfWar.reward());
    // Both turf-war sides are registered as guards, so the loot is locked.
    assert_eq!(event.cohorts.len(), 2);
    assert_eq!(city.active_cohorts(), 2);
    assert_eq!(
        city.event_guards_alive(0),
        2 * u32::from(GTA_EVENT_COHORT_SIZE)
    );
    assert!(city.claim_event(0).is_none());

    let events = city.tick(GTA_STREET_EVENT_DURATION_SECS, EscapeZone::Street);
    assert_eq!(
        events,
        vec![GtaEvent::StreetEventExpired {
            kind: StreetEventKind::TurfWar
        }]
    );
    assert_eq!(city.active_events().count(), 0);
    // Expiry despawns the event guards with it.
    assert_eq!(city.active_cohorts(), 0);
    assert_eq!(
        city.schedule.next_in,
        GTA_STREET_EVENT_INTERVAL_SECS - GTA_STREET_EVENT_DURATION_SECS
    );

    // The next event rotates to the VIP cash drop on a new anchor.
    let events = city.tick(
        GTA_STREET_EVENT_INTERVAL_SECS - GTA_STREET_EVENT_DURATION_SECS,
        EscapeZone::Street,
    );
    assert_eq!(
        events,
        vec![GtaEvent::StreetEventStarted {
            kind: StreetEventKind::VipCashDrop,
            anchor: 1,
        }]
    );

    let (guard, vip_cohorts) = {
        let vip = city.active_events().next().expect("cash drop live");
        (vip.cohorts[0], vip.cohorts.len())
    };
    assert_eq!(vip_cohorts, 1);
    assert_eq!(city.event_guards_alive(1), u32::from(GTA_EVENT_COHORT_SIZE));
    assert!(city.claim_event(1).is_none(), "guards still hold the drop");
    assert!(city.apply_cohort_casualties(guard, GTA_EVENT_COHORT_SIZE));
    let events = city.tick(0.05, EscapeZone::Street);
    assert!(events.iter().any(|event| matches!(
        event,
        GtaEvent::CohortWiped { id, faction: GangFaction::BlackLotus } if *id == guard
    )));
    assert_eq!(city.event_guards_alive(1), 0);

    let cash = city.cash;
    let reputation = city.reputation;
    let reward = city.claim_event(1).expect("cash drop claimed");
    assert_eq!(reward, StreetEventKind::VipCashDrop.reward());
    assert_eq!(city.cash, cash + reward.cash);
    assert_eq!(city.reputation, reputation + reward.reputation);
    assert_eq!(city.events_claimed, 1);
    assert!(city.claim_event(1).is_none());

    // The scheduler never exceeds the active event cap.
    city.tick(GTA_STREET_EVENT_INTERVAL_SECS * 4.0, EscapeZone::Street);
    assert!(city.active_events().count() <= GTA_MAX_ACTIVE_EVENTS);
}

#[test]
fn robbery_props_and_gang_cohorts_expose_phase_three_and_four_hooks() {
    let mut city = GtaState::new();
    let register = city.register_prop(RobberyPropKind::Register, 4, 850);
    let safe = city.register_prop(RobberyPropKind::Safe, 5, 2_400);
    let camera = city.register_prop(RobberyPropKind::Camera, 6, 999);
    let breaker = city.register_prop(RobberyPropKind::Breaker, 7, 0);
    assert_eq!(city.snapshot().props_remaining, 2);
    // Support props never hold cash.
    assert_eq!(city.prop(camera).map(|prop| prop.cash), Some(0));

    assert_eq!(city.rob_prop(register), Some(850));
    assert_eq!(city.rob_prop(register), None);
    assert_eq!(city.cash, GTA_STARTING_CASH + 850);
    assert_eq!(city.rob_prop(camera), None);
    assert!(city.disable_prop(camera));
    assert!(!city.disable_prop(camera));
    assert!(city.disable_prop(breaker));
    assert_eq!(city.rob_prop(safe), Some(2_400));
    assert_eq!(city.snapshot().props_remaining, 0);

    let cohort = city.register_cohort(GangFaction::NeonDragons, 2, 3);
    assert_eq!(city.active_cohorts(), 1);
    assert_eq!(city.cohort(cohort).map(|c| c.alive), Some(3));
    assert!(!city.apply_cohort_casualties(cohort, 2));
    assert_eq!(city.cohort(cohort).map(|c| c.alive), Some(1));
    let events = city.tick(0.1, EscapeZone::Street);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, GtaEvent::CohortWiped { .. }))
    );
    assert!(city.apply_cohort_casualties(cohort, 5));
    let events = city.tick(0.1, EscapeZone::Street);
    assert!(events.contains(&GtaEvent::CohortWiped {
        id: cohort,
        faction: GangFaction::NeonDragons,
    }));
    assert_eq!(city.active_cohorts(), 0);
    assert_eq!(city.snapshot().cohorts_active, 0);
}

#[test]
fn phase4a_cohort_specs_cover_every_gang_anchor() {
    let specs = gang_cohort_specs();
    assert_eq!(specs.len(), 6);
    assert!(specs.iter().all(|spec| spec.size <= 2));
    // Every contract must have at least one linked patrol, otherwise a
    // contract accepted from the storefront spawn would have no guards to
    // wipe and could never pay its kill objective.
    for mission in MissionId::ALL {
        assert!(
            specs.iter().any(|spec| spec.mission == Some(mission)),
            "{} has no linked gang cohort",
            mission.title()
        );
    }
    let mut anchors = Vec::new();
    for spec in &specs {
        assert!(GangFaction::ALL.contains(&spec.faction));
        assert!(spec.size > 0);
        assert!(spec.lieutenants <= spec.size);
        assert!(
            crate::map_hk_cyberpunk::v022_gta_anchors::anchor_by_id(spec.anchor_id).is_some(),
            "{} must resolve in the Phase 3a catalogue",
            spec.anchor_id
        );
        anchors.push(spec.anchor_id);
    }
    anchors.sort_unstable();
    anchors.dedup();
    assert_eq!(anchors.len(), specs.len(), "cohort anchors must be unique");

    let mut city = GtaState::new();
    let ids: Vec<u32> = specs
        .iter()
        .map(|spec| city.register_cohort_spec(spec))
        .collect();
    assert_eq!(city.active_cohorts(), specs.len());
    assert_eq!(city.snapshot().cohorts_active, specs.len() as u32);
    for (id, spec) in ids.iter().zip(specs.iter()) {
        let cohort = city.cohort(*id).expect("registered cohort");
        assert_eq!(cohort.faction, spec.faction);
        assert_eq!(cohort.alive, spec.size);
        assert_eq!(cohort.mission, spec.mission);
    }
    assert_eq!(
        city.cohort(ids[0]).map(|cohort| cohort.faction),
        Some(GangFaction::NeonDragons)
    );
}

#[test]
fn gang_faction_profiles_differ_by_role() {
    assert_eq!(GangFaction::ALL.len(), 3);
    let dragons = GangFaction::NeonDragons.profile();
    let chrome = GangFaction::KowloonChrome.profile();
    let lotus = GangFaction::BlackLotus.profile();

    assert_eq!(dragons.primary_weapon, "MP9");
    assert_eq!(chrome.primary_weapon, "AK-47");
    assert_eq!(lotus.primary_weapon, "M4A1-S");
    assert_ne!(dragons.primary_weapon, chrome.primary_weapon);
    assert_ne!(chrome.primary_weapon, lotus.primary_weapon);

    // Armour plates on the depot guards, marksman accuracy on Black-Lotus.
    assert!(chrome.armor > lotus.armor && lotus.armor > dragons.armor);
    assert!(lotus.accuracy > chrome.accuracy && chrome.accuracy > dragons.accuracy);
    assert!(dragons.flank_bias > lotus.flank_bias);
    assert!(dragons.aggression > chrome.aggression);
    assert!(dragons.retreat_at > chrome.retreat_at);
    assert!(chrome.preferred_range > dragons.preferred_range);
    assert!(lotus.preferred_range > chrome.preferred_range);

    assert!(lotus.laser_sight && lotus.suppressed && lotus.throws_flash);
    assert!(dragons.throws_frag && !dragons.suppressed);
    assert_eq!(dragons.grenade, "MOLOTOV");
    assert_eq!(lotus.grenade, "FLASHBANG");

    for faction in GangFaction::ALL {
        assert_eq!(GangFaction::from_wire(faction.as_wire()), Some(faction));
        assert!(!faction.label().is_empty());
    }
}

#[test]
fn gang_kills_advance_the_linked_contract_and_a_wipe_pays_the_stage() {
    let mut city = GtaState::new();
    city.accept_mission(MissionId::NeonShakedown);
    let spec = gang_cohort_specs()
        .into_iter()
        .find(|spec| spec.mission == Some(MissionId::NeonShakedown))
        .expect("Neon Dragons feed Neon Shakedown");
    let cohort = city.register_cohort_spec(&spec);
    let before = city
        .active_mission()
        .map(|mission| mission.progress)
        .unwrap();
    let events = city.on_cohort_kills(cohort, 1, 0);
    assert!(events.is_empty(), "one kill does not complete an objective");
    let after = city
        .active_mission()
        .map(|mission| mission.progress)
        .unwrap();
    assert!(after > before, "a kill advances the linked objective");

    // Wiping the cohort emits CohortWiped and pays the mission stage.
    assert!(city.apply_cohort_casualties(cohort, spec.size));
    let events = city.tick(0.05, EscapeZone::Street);
    assert!(events.contains(&GtaEvent::CohortWiped {
        id: cohort,
        faction: GangFaction::NeonDragons,
    }));
    let objective = city
        .active_mission()
        .map(|mission| mission.objective)
        .unwrap_or(u32::MAX);
    assert!(
        objective >= 1 || city.active_mission().is_none(),
        "the wipe pays the current stage"
    );
    assert_eq!(city.cohort(cohort), None);
}

#[test]
fn phase4a_events_spawn_faction_cohorts_and_snapshot_round_trips() {
    let mut city = GtaState::new();
    city.tick(GTA_STREET_EVENT_INTERVAL_SECS, EscapeZone::Street);
    let turf = city.active_events().next().expect("turf war live");
    let factions: Vec<GangFaction> = turf
        .cohorts
        .iter()
        .filter_map(|id| city.cohort(*id).map(|cohort| cohort.faction))
        .collect();
    assert_eq!(
        factions,
        vec![GangFaction::NeonDragons, GangFaction::KowloonChrome]
    );

    let snapshot = city.snapshot();
    assert_eq!(snapshot.events, city.events);
    assert_eq!(snapshot.cohorts_active, 2);
    assert_eq!(snapshot, city.snapshot(), "snapshot is deterministic");

    // The wire snapshot carries cash/heat/mission/events across a reload.
    city.cash = 4_200;
    city.wanted.set_stars(2);
    city.accept_mission(MissionId::CanalCourier);
    let wire = city.net_state();
    let mut remote = GtaState::new();
    assert!(remote.apply_remote(&wire));
    assert_eq!(remote.cash, 4_200);
    assert_eq!(remote.wanted.stars(), wire.heat_stars);
    assert_eq!(remote.wanted.stars(), city.wanted.stars());
    assert_eq!(
        remote.active_mission().map(|mission| mission.id),
        Some(MissionId::CanalCourier)
    );
    assert_eq!(remote.events.len(), city.events.len());
    assert_eq!(remote.events[0].kind, StreetEventKind::TurfWar);
}

#[test]
fn gunfire_and_robbery_hooks_escalate_heat() {
    let mut city = GtaState::new();
    // W1: a single public shot is no longer a star.
    assert!(city.on_gunshot().is_empty());
    assert_eq!(city.wanted.stars(), 0);
    assert_eq!(city.wanted.heat, GTA_GUNFIRE_HEAT);
    // Sustained public fire still escalates: five credits, one per
    // simulation second, cross the first threshold at ~4 s.
    let mut events = Vec::new();
    for _ in 0..4 {
        city.tick(1.0, EscapeZone::Street);
        events.extend(city.on_gunshot());
    }
    assert_eq!(
        events,
        vec![GtaEvent::HeatEscalated {
            tier: HeatTier::PatrolInvestigate,
            stars: 1,
        }]
    );
    // A witness statement does not cross the next threshold.
    assert!(city.report_crime(HeatCrime::CivilianWitness).is_empty());
    assert_eq!(city.wanted.stars(), 1);
    // The robbery alarm does.
    let events = city.on_robbery_alarm();
    assert!(matches!(
        events.first(),
        Some(GtaEvent::HeatEscalated { stars: 2, .. })
    ));

    // Wanted heat escapes after enough quiet time in the MTR tunnels.
    let mut escaped = false;
    for _ in 0..20 {
        escaped |= city
            .tick(1.0, EscapeZone::MtrTunnel)
            .contains(&GtaEvent::HeatCleared);
    }
    assert!(escaped);
    assert_eq!(city.wanted.stars(), 0);
}

#[test]
fn gta_state_round_trips_through_the_gta_state_channel() {
    let mut city = GtaState::new();
    city.accept_mission(MissionId::DataCathedral);
    city.advance_mission(1.0);
    city.tick(GTA_STREET_EVENT_INTERVAL_SECS, EscapeZone::Street);
    for _ in 0..4 {
        city.on_robbery_alarm();
    }

    let wire = city.net_state();
    assert_eq!(wire.phase, engine_core::net_protocol::gta_phase::CONTRACT);
    assert_eq!(wire.cash, city.cash);
    assert_eq!(wire.reputation, city.reputation);
    assert_eq!(wire.heat_stars, city.wanted.stars());
    assert_eq!(wire.heat, city.wanted.heat);
    assert_eq!(wire.tier, city.wanted.tier().as_wire());
    assert_eq!(wire.next_event_in, city.schedule.next_in);
    let mission = wire.mission.as_ref().expect("mission on the wire");
    assert_eq!(mission.id, "data_cathedral");
    assert_eq!(mission.fixer, "zero_nine");
    assert_eq!(
        mission.phase,
        engine_core::net_protocol::gta_mission_phase::ACTIVE
    );
    assert_eq!(mission.objective, 1);
    assert_eq!(mission.objective_count, 3);
    assert_eq!(mission.payout_cash, MissionId::DataCathedral.payout().cash);
    assert_eq!(wire.events.len(), 1);
    assert_eq!(wire.events[0].kind, "turf_war");

    // JSON round-trip matches what the SFU will publish.
    let json = serde_json::to_value(&wire).expect("serialise");
    let decoded: engine_core::GtaNetState = serde_json::from_value(json).expect("deserialise");
    assert_eq!(decoded, wire);

    // A fresh city adopts the shared fields from the wire frame.
    let mut remote = GtaState::new();
    assert!(remote.apply_remote(&decoded));
    assert_eq!(remote.cash, city.cash);
    assert_eq!(remote.reputation, city.reputation);
    assert_eq!(remote.wanted.stars(), city.wanted.stars());
    assert_eq!(remote.phase(), GtaPhase::Contract);
    assert_eq!(
        remote.active_mission().map(|mission| mission.id),
        Some(MissionId::DataCathedral)
    );
    assert_eq!(remote.active_events().count(), 1);
    assert_eq!(
        remote.active_events().next().map(|e| e.kind),
        Some(StreetEventKind::TurfWar)
    );
    // Re-applying the same frame is a no-op.
    assert!(!remote.apply_remote(&decoded));
}

#[test]
fn wire_ids_round_trip_for_every_fixer_mission_and_event() {
    for fixer in FixerId::ALL {
        assert_eq!(FixerId::from_wire(fixer.as_wire()), Some(fixer));
    }
    for mission in MissionId::ALL {
        assert_eq!(MissionId::from_wire(mission.as_wire()), Some(mission));
        assert_eq!(
            mission.fixer(),
            MissionId::from_wire(mission.as_wire()).unwrap().fixer()
        );
        assert!(!mission.objectives().is_empty());
    }
    for kind in StreetEventKind::ALL {
        assert_eq!(StreetEventKind::from_wire(kind.as_wire()), Some(kind));
    }
    for prop in RobberyPropKind::ALL {
        assert_eq!(RobberyPropKind::from_wire(prop.as_wire()), Some(prop));
    }
    for faction in GangFaction::ALL {
        assert_eq!(GangFaction::from_wire(faction.as_wire()), Some(faction));
    }
    for phase in [
        MissionPhase::Offered,
        MissionPhase::Active,
        MissionPhase::Completed,
        MissionPhase::Failed,
    ] {
        assert_eq!(MissionPhase::from_wire(phase.as_wire()), Some(phase));
    }
    for phase in [GtaPhase::FreeRoam, GtaPhase::Contract] {
        assert_eq!(GtaPhase::from_wire(phase.as_wire()), Some(phase));
    }
    for tier in [
        HeatTier::Clear,
        HeatTier::PatrolInvestigate,
        HeatTier::CyberSwat,
        HeatTier::ExoResponse,
    ] {
        assert!(!tier.as_wire().is_empty());
        assert!(!tier.label().is_empty());
    }
    assert_eq!(FixerId::from_wire("unknown"), None);
    assert_eq!(MissionId::from_wire("unknown"), None);
}

#[test]
fn escape_zone_reads_tunnel_and_midlevels_from_the_world_position() {
    assert_eq!(escape_zone_at(GTA_MTR_ZONE_CENTER), EscapeZone::MtrTunnel);
    // Tunnel wins over the elevated check when the two overlap.
    assert_eq!(
        escape_zone_at([GTA_MTR_ZONE_CENTER[0], 9.0, GTA_MTR_ZONE_CENTER[2]]),
        EscapeZone::MtrTunnel
    );
    assert_eq!(
        escape_zone_at([0.0, GTA_MIDLEVELS_MIN_Y, -30.0]),
        EscapeZone::MidLevelsAlley
    );
    assert_eq!(escape_zone_at([0.0, 0.2, -30.0]), EscapeZone::Street);
    // The tunnel boundary is inclusive at the documented radius.
    assert_eq!(
        escape_zone_at([
            GTA_MTR_ZONE_CENTER[0] + GTA_MTR_ZONE_RADIUS,
            0.25,
            GTA_MTR_ZONE_CENTER[2]
        ]),
        EscapeZone::MtrTunnel
    );
    assert_eq!(
        escape_zone_at([
            GTA_MTR_ZONE_CENTER[0] + GTA_MTR_ZONE_RADIUS + 0.1,
            0.25,
            GTA_MTR_ZONE_CENTER[2]
        ]),
        EscapeZone::Street
    );
}

#[test]
fn response_spawner_escalates_with_the_tier_and_despawns_when_heat_drops() {
    let mut response = GtaResponse::new();
    assert_eq!(response.active_units(), 0);

    let directive = response.sync(HeatTier::PatrolInvestigate, 4);
    assert_eq!(directive.spawn.len(), 2);
    assert!(directive.despawn.is_empty());
    assert_eq!(
        directive.spawn[0].1,
        ResponseSpawn {
            unit: ResponseUnit::FootPatrol,
            anchor: 0
        }
    );
    assert_eq!(
        directive.spawn[1].1,
        ResponseSpawn {
            unit: ResponseUnit::PatrolCar,
            anchor: 1
        }
    );
    assert!(response.force.iter().all(|s| s.unit.is_combatant()));

    // Staying at the same tier does nothing.
    let directive = response.sync(HeatTier::PatrolInvestigate, 4);
    assert!(directive.spawn.is_empty() && directive.despawn.is_empty());

    // 3 stars swaps the patrols for a smaller Cyber-SWAT force.
    let directive = response.sync(HeatTier::CyberSwat, 4);
    assert_eq!(directive.despawn, vec![1]);
    assert_eq!(
        response.force,
        vec![ResponseSpawn {
            unit: ResponseUnit::CyberSwatVan,
            anchor: 0
        }]
    );

    // 4-5 stars turns the van slot into the exo and adds the sniper + van.
    let directive = response.sync(HeatTier::ExoResponse, 4);
    assert_eq!(directive.spawn.len(), 3);
    assert_eq!(directive.spawn[0].0, 0);
    assert_eq!(directive.spawn[0].1.unit, ResponseUnit::ArmoredExo);
    assert!(
        response
            .force
            .iter()
            .any(|spawn| spawn.unit == ResponseUnit::ArmoredExo)
    );
    assert!(
        response
            .force
            .iter()
            .any(|spawn| spawn.unit == ResponseUnit::RooftopSniper)
    );
    assert_eq!(response.active_units(), 3);

    // Cooling to zero despawns every body.
    let directive = response.sync(HeatTier::Clear, 4);
    assert_eq!(directive.despawn, vec![0, 1, 2]);
    assert_eq!(response.active_units(), 0);
    assert!(response.force.is_empty());

    // Manual clear reports the slots that must be emptied.
    response.sync(HeatTier::PatrolInvestigate, 4);
    assert_eq!(response.clear(), vec![0, 1]);
    assert_eq!(response.tier, HeatTier::Clear);
}

#[test]
fn profile_round_trips_wallet_reputation_and_stash_through_the_store() {
    let mut city = GtaState::new();
    city.cash = 7_200;
    city.reputation = 140;
    city.stash.credits = 2_100;
    city.missions_completed = 2;
    city.events_claimed = 1;

    let mut store = MemoryGtaStash::default();
    city.save_profile(&mut store).expect("profile save");

    let mut restored = GtaState::new();
    restored.load_profile(&store);
    assert_eq!(restored.cash, 7_200);
    assert_eq!(restored.reputation, 140);
    assert_eq!(restored.stash.credits, 2_100);
    assert_eq!(restored.missions_completed, 2);
    assert_eq!(restored.events_claimed, 1);
    // The live loop stays session-local.
    assert!(restored.mission.is_none());
    assert_eq!(restored.wanted.heat, 0.0);
    assert_eq!(restored.schedule.spawned, 0);
}

#[test]
fn every_fixer_owns_one_of_the_four_missions() {
    for fixer in FixerId::ALL {
        assert_eq!(fixer.mission().fixer(), fixer);
        assert!(MissionId::ALL.contains(&fixer.mission()));
    }
    assert_eq!(FixerId::AuntieMei.mission(), MissionId::NeonShakedown);
    assert_eq!(FixerId::BigFai.mission(), MissionId::HarbourHaul);
}

#[test]
fn fixer_ids_match_the_four_character_asset_folders() {
    let root = crate::runtime_paths::asset_path("assets/characters");
    for fixer in FixerId::ALL {
        let dir = root.join(fixer.as_wire());
        let glb = dir.join(format!("{}.glb", fixer.as_wire()));
        assert!(glb.is_file(), "missing fixer GLB {}", glb.display());
        for tex in ["albedo.png", "rough.png"] {
            assert!(
                dir.join(tex).is_file(),
                "missing {} for {}",
                tex,
                fixer.as_wire()
            );
        }
    }
    assert_eq!(
        FixerId::ALL.map(FixerId::as_wire),
        ["auntie_mei", "kieran_vance", "zero_nine", "big_fai"]
    );
}

#[test]
fn phase3b_registers_every_phase3a_anchor_as_a_prop() {
    let specs = robbery_specs();
    let count = |kind: RobberyPropKind| specs.iter().filter(|s| s.kind == kind).count();
    assert_eq!(count(RobberyPropKind::Register), 5);
    assert_eq!(count(RobberyPropKind::Safe), 5);
    assert_eq!(count(RobberyPropKind::Camera), 6);
    assert_eq!(count(RobberyPropKind::SecurityBox), 5);
    assert_eq!(count(RobberyPropKind::Breaker), 4);
    assert_eq!(count(RobberyPropKind::BribeTerminal), 3);
    assert_eq!(specs.len(), 28);

    let unique: std::collections::HashSet<_> =
        specs.iter().map(|spec| spec.anchor_id.as_str()).collect();
    assert_eq!(
        unique.len(),
        specs.len(),
        "anchor ids must be stable/unique"
    );
    for (store, spec) in crate::map_hk_cyberpunk::v022_gta_anchors::stores()
        .iter()
        .zip(specs.iter().take(5))
    {
        assert_eq!(spec.anchor_id, store.register.id);
        assert_eq!(spec.store.as_deref(), Some(store.anchor.id));
        assert_eq!(spec.cash, GTA_REGISTER_CASH);
    }
    assert!(
        specs
            .iter()
            .filter(|s| s.kind.is_lootable())
            .all(|s| s.store.is_some())
    );

    let mut city = GtaState::new();
    let ids = city.register_specs(&specs);
    assert_eq!(ids.len(), specs.len());
    assert!(
        city.props
            .iter()
            .filter(|prop| prop.kind.is_lootable())
            .all(|prop| prop.alarm_linked)
    );
}

#[test]
fn hold_timers_cover_registers_safes_and_bribes_and_restart_on_cancel() {
    assert_eq!(hold_required_secs(RobberyPropKind::Register), Some(4.0));
    assert_eq!(hold_required_secs(RobberyPropKind::Safe), Some(8.0));
    assert_eq!(
        hold_required_secs(RobberyPropKind::BribeTerminal),
        Some(1.5)
    );
    assert_eq!(hold_required_secs(RobberyPropKind::Camera), None);

    let mut timer = HoldTimer::new(7, RobberyPropKind::Register).unwrap();
    assert!(!timer.advance(3.9));
    assert!((timer.progress() - 0.975).abs() < 1e-4);
    // Releasing drops the timer; the next hold starts from zero.
    let mut restarted = HoldTimer::new(7, RobberyPropKind::Register).unwrap();
    assert_eq!(restarted.progress(), 0.0);
    assert!(!restarted.advance(1.0));
    assert!(restarted.advance(3.0));

    let mut safe = HoldTimer::new(8, RobberyPropKind::Safe).unwrap();
    assert!(!safe.advance(7.99));
    assert!(safe.advance(0.01));
}

#[test]
fn silent_alarm_needs_a_live_link_and_loud_breach_is_a_robbery_alarm() {
    let mut city = GtaState::new();
    let register = city.register_prop_linked(
        RobberyPropKind::Register,
        0,
        String::from("reg_a"),
        Some(String::from("store_a")),
        GTA_REGISTER_CASH,
    );
    city.register_prop_linked(
        RobberyPropKind::Camera,
        1,
        String::from("cam_a"),
        Some(String::from("store_a")),
        0,
    );
    city.refresh_alarm_links();
    assert!(city.prop(register).unwrap().alarm_linked);

    let outcome = city.crack_prop(register).unwrap();
    assert_eq!(outcome.cash, GTA_REGISTER_CASH);
    assert_eq!(outcome.alarm, Some(AlarmKind::Silent));
    assert_eq!(city.wanted.stars(), 0, "silent alarms add no stars");
    assert_eq!(city.alarm.unwrap().kind, AlarmKind::Silent);

    let clean_register = city.register_prop_linked(
        RobberyPropKind::Safe,
        2,
        String::from("safe_b"),
        Some(String::from("store_b")),
        GTA_SAFE_CASH,
    );
    let camera = city.register_prop_linked(
        RobberyPropKind::Camera,
        3,
        String::from("cam_b"),
        Some(String::from("store_b")),
        0,
    );
    city.refresh_alarm_links();
    assert!(city.disable_prop(camera));
    assert!(!city.prop(clean_register).unwrap().alarm_linked);
    assert_eq!(city.crack_prop(clean_register).unwrap().alarm, None);

    let loud = city.register_prop_linked(
        RobberyPropKind::Register,
        4,
        String::from("reg_c"),
        Some(String::from("store_c")),
        GTA_REGISTER_CASH,
    );
    let outcome = city.breach_prop(loud).unwrap();
    assert_eq!(outcome.alarm, Some(AlarmKind::Loud));
    assert_eq!(city.alarm.unwrap().kind, AlarmKind::Loud);
    // W1: the lock shot now reports the robbery alarm itself instead of
    // relying on ordinary gunfire, so the quieter discharge rule cannot
    // make it inert. The escalation is queued for the next rules call (the
    // loud-lock host path reports the shot immediately afterwards).
    let events = city.on_gunshot();
    assert!(
        matches!(
            events.first(),
            Some(GtaEvent::HeatEscalated { stars: 2, .. })
        ),
        "{events:?}"
    );
    assert_eq!(
        city.wanted.stars(),
        2,
        "a lock shot is a high-severity robbery, not ordinary gunfire"
    );
}

#[test]
fn disabling_cctv_and_throwing_a_breaker_cuts_store_links() {
    let mut city = GtaState::new();
    let store = Some(String::from("store_hk"));
    let register = city.register_prop_linked(
        RobberyPropKind::Register,
        0,
        String::from("reg"),
        store.clone(),
        GTA_REGISTER_CASH,
    );
    let camera = city.register_prop_linked(
        RobberyPropKind::Camera,
        1,
        String::from("cam"),
        store.clone(),
        0,
    );
    let alarm_box = city.register_prop_linked(
        RobberyPropKind::SecurityBox,
        2,
        String::from("box"),
        store.clone(),
        0,
    );
    let breaker = city.register_prop_linked(
        RobberyPropKind::Breaker,
        3,
        String::from("breaker"),
        store,
        0,
    );
    city.refresh_alarm_links();
    assert!(city.prop(register).unwrap().alarm_linked);

    assert!(city.disable_prop(camera));
    assert!(!city.disable_prop(camera), "already disabled");
    assert!(
        city.prop(register).unwrap().alarm_linked,
        "alarm box still live"
    );
    assert!(city.disable_prop(alarm_box));
    assert!(!city.prop(register).unwrap().alarm_linked, "link fully cut");
    assert!(
        !city.disable_prop(register),
        "lootables are not disableable"
    );

    assert!(city.disable_prop(breaker));
    assert!(city.prop(camera).unwrap().disabled);
    assert!(city.prop(breaker).unwrap().disabled);
}

#[test]
fn bribe_terminal_charges_cash_cools_down_and_reports_shortfalls() {
    let mut city = GtaState::new();
    city.cash = 5_000;
    let terminal = city.register_prop(RobberyPropKind::BribeTerminal, 0, 0);
    city.wanted.set_stars(3);
    let receipt = city.use_bribe_terminal(terminal).expect("bribe");
    assert_eq!(receipt.cost, 4_500);
    assert_eq!(city.cash, 500);
    assert_eq!(city.wanted.stars(), 0);
    assert!(city.bribe_cooldown(terminal) > 0.0);
    match city.use_bribe_terminal(terminal) {
        Err(BribeError::Cooldown { secs }) => assert!(secs > 0.0),
        other => panic!("expected cooldown, got {other:?}"),
    }

    city.tick(GTA_BRIBE_TERMINAL_COOLDOWN_SECS + 1.0, EscapeZone::Street);
    assert_eq!(city.bribe_cooldown(terminal), 0.0);
    city.cash = 0;
    city.wanted.set_stars(2);
    let err = city.use_bribe_terminal(terminal).unwrap_err();
    assert_eq!(err.to_string(), "bribe costs $3000");
}

#[test]
fn robbery_cash_survives_profile_round_trip() {
    let mut city = GtaState::new();
    city.reputation = 42;
    let register = city.register_prop(RobberyPropKind::Register, 0, GTA_REGISTER_CASH);
    city.crack_prop(register).expect("crack");

    let mut store = MemoryGtaStash::default();
    city.save_profile(&mut store).expect("profile save");
    let mut restored = GtaState::new();
    restored.load_profile(&store);
    assert_eq!(restored.cash, GTA_STARTING_CASH + GTA_REGISTER_CASH);
    assert_eq!(restored.reputation, 42);
    assert!(restored.props.is_empty(), "props are session-local");
}

// -- Phase 4b armoured cash transport --------------------------------

#[test]
fn transport_route_advances_through_the_six_cash_beats() {
    use crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints;

    let mut city = GtaState::new();
    assert!(city.spawn_transport());
    let route = cash_route_waypoints();
    assert_eq!(route.len(), 6);
    // The van spawns on the authored depot lane, not on the raw anchor, and
    // the first cash beat is already served at spawn.
    let start = Vec3::from(city.transport().expect("transport").pos);
    assert!(
        start.distance(route[0].anchor.pos) <= 0.5,
        "van spawns on the depot lane stop {start:?}"
    );
    assert_eq!(
        city.transport().expect("transport").beat,
        1,
        "the van starts on the first cash-route stop"
    );
    assert!(
        city.transport().expect("transport").route.length > 45.0,
        "the authored cash route follows the tramway and doubles back at the east switch"
    );

    let far = [400.0, 0.0, 400.0];
    let mut last_beat = 0;
    let mut saw_drop_off = false;
    for _ in 0..2_000 {
        city.tick_transport(0.05, far, [0.0, 0.0, 0.0], None);
        let transport = city.transport().expect("transport");
        assert!(transport.beat >= last_beat, "beat order is monotonic");
        last_beat = transport.beat;
        saw_drop_off |= transport.beat == route.len();
        if transport.phase == TransportPhase::Escaped {
            break;
        }
    }
    let transport = city.transport().expect("transport");
    assert!(
        saw_drop_off,
        "the van reached the final drop-off beat (beat={} cursor={} pos={:?} phase={:?} points={} stops={:?})",
        transport.beat,
        transport.cursor,
        transport.pos,
        transport.phase,
        transport.route.points.len(),
        transport.route.stops
    );
    assert_eq!(transport.phase, TransportPhase::Escaped);
    assert_eq!(transport.beat, route.len());
    // The final drop anchor sits mid-carriageway (z -12), so the van halts
    // on the authored lane stop at the end of the route, 2.95 m south of it.
    let last = Vec3::from(*transport.route.points.last().expect("route end"));
    assert!(
        Vec3::from(transport.pos).distance(last) <= 4.6,
        "the van halts at the end of the authored route (pos={:?} end={last:?})",
        transport.pos
    );
    assert!(
        Vec3::from(transport.pos).distance(route[5].anchor.pos) <= 7.5,
        "the van halts alongside the final drop anchor (pos={:?})",
        transport.pos
    );
}

#[test]
fn transport_ambush_spawns_escorts_and_raises_wanted_heat() {
    let mut city = GtaState::new();
    assert!(city.spawn_transport());
    let pos = city.transport().expect("transport").pos;
    // Standing inside the radius at spawn does not trip the ambush; the
    // player has to leave the radius first (spawn is 6 m from the depot).
    let inside = city.tick_transport(0.016, [pos[0] + 2.0, pos[1], pos[2]], [0.0, 0.0, 0.0], None);
    assert!(
        !inside
            .iter()
            .any(|event| matches!(event, GtaEvent::TransportAmbushed { .. })),
        "spawning inside the route radius must not insta-trip the ambush"
    );
    city.tick_transport(
        0.016,
        [pos[0] + 40.0, pos[1], pos[2]],
        [1.0, 0.0, 0.0],
        None,
    );
    // Walking back in *deliberately* (input toward the van) trips it.
    let events = city.tick_transport(
        0.016,
        [pos[0] + 2.0, pos[1], pos[2]],
        [-1.0, 0.0, 0.0],
        None,
    );
    assert!(events.iter().any(|event| matches!(
        event,
        GtaEvent::TransportAmbushed {
            stars: 2,
            escorts: 3
        }
    )));
    let transport = city.transport().expect("transport");
    assert_eq!(transport.phase, TransportPhase::Ambushed);
    assert_eq!(city.wanted.stars(), 2);
    assert_eq!(transport.escorts.len(), 1);
    assert_eq!(transport.waves, 1);
    let escort = city.cohort(transport.escorts[0]).expect("escort cohort");
    assert_eq!(escort.faction, GangFaction::KowloonChrome);
    assert_eq!(
        u32::from(escort.alive),
        u32::from(GTA_TRANSPORT_ESCORT_SIZE)
    );
    assert_eq!(
        city.transport_escorts_alive(),
        u32::from(GTA_TRANSPORT_ESCORT_SIZE)
    );
}

#[test]
fn van_driving_past_an_idle_player_does_not_raise_wanted_heat() {
    // Regression: the van's ambient route crosses the player's spawn, so a
    // stationary player used to be handed a wanted level the moment the van
    // rolled into range. The ambush is a player crime and must only trip
    // when the player steers into the van.
    let mut city = GtaState::new();
    assert!(city.spawn_transport());
    let start = city.transport().expect("transport").pos;
    // Player parks well outside the radius, so the ambush arms.
    let far = [start[0] + 40.0, start[1], start[2]];
    city.tick_transport(0.016, far, [0.0, 0.0, 0.0], None);
    assert!(city.transport().expect("transport").ambush_armed);
    // The van (not the player) closes the gap: park it 10 m from a player
    // who is standing still, then shove that player toward the van. Without
    // steering input the ambush must never trip.
    let van_x = start[0] + 12.0;
    let mut player = [van_x + 10.0, start[1], start[2]];
    city.transport_mut().expect("transport").pos = [van_x, start[1], start[2]];
    for _ in 0..8 {
        player[0] -= 0.4; // shoved toward the van, but the player is not steering
        let events = city.tick_transport(0.016, player, [0.0, 0.0, 0.0], None);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, GtaEvent::TransportAmbushed { .. })),
            "the van driving to an idle player must not trip the ambush"
        );
    }
    assert_eq!(
        city.transport().expect("transport").phase,
        TransportPhase::EnRoute
    );
    assert_eq!(
        city.wanted.stars(),
        0,
        "no wanted level without player action"
    );
}

#[test]
fn transport_doors_open_only_after_the_health_threshold() {
    let mut city = GtaState::new();
    assert!(city.spawn_transport());
    city.ambush_transport();
    assert_eq!(
        city.transport().expect("transport").doors_hp,
        GTA_TRANSPORT_DOOR_HP
    );

    city.damage_transport_doors(GTA_TRANSPORT_DOOR_HP - 40.0);
    let transport = city.transport().expect("transport");
    assert_eq!(transport.phase, TransportPhase::Ambushed);
    assert_eq!(transport.doors_hp, 40.0);
    assert!(transport.loot.is_empty());

    let events = city.damage_transport_doors(45.0);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, GtaEvent::TransportDoorsOpened { loot: 6 }))
    );
    let transport = city.transport().expect("transport");
    assert_eq!(transport.phase, TransportPhase::DoorsOpen);
    assert_eq!(transport.doors_hp, 0.0);
    assert_eq!(
        transport.loot.len(),
        usize::from(GTA_TRANSPORT_CASH_BUNDLES + GTA_TRANSPORT_INTEL_CRATES)
    );
    assert_eq!(transport.loot_remaining(), 6);
    assert_eq!(
        transport.escorts.len(),
        2,
        "wave two joins on the open doors"
    );
    let last = city
        .cohort(*transport.escorts.last().expect("wave two"))
        .expect("wave two cohort");
    assert_eq!(last.faction, GangFaction::BlackLotus);
}

#[test]
fn transport_loot_pays_wallet_and_stash_until_haul_secured() {
    let mut city = GtaState::new();
    assert!(city.spawn_transport());
    city.ambush_transport();
    city.open_transport_doors();
    let positions: Vec<[f32; 3]> = city
        .transport()
        .expect("transport")
        .loot
        .iter()
        .map(|loot| loot.pos)
        .collect();
    let cash_before = city.cash;
    let stash_before = city.stash.credits;
    for (index, pos) in positions.iter().enumerate() {
        let pickup = city.pickup_transport_loot(*pos).expect("pickup");
        assert_eq!(
            pickup.haul_secured,
            index == positions.len() - 1,
            "only the last piece secures the haul"
        );
    }
    let transport = city.transport().expect("transport");
    assert_eq!(transport.phase, TransportPhase::HaulSecured);
    assert_eq!(transport.loot_remaining(), 0);
    assert_eq!(
        city.cash - cash_before,
        GTA_TRANSPORT_BUNDLE_CASH * i32::from(GTA_TRANSPORT_CASH_BUNDLES)
    );
    assert_eq!(
        city.stash.credits - stash_before,
        GTA_TRANSPORT_INTEL_STASH * i32::from(GTA_TRANSPORT_INTEL_CRATES)
    );
    assert_eq!(
        city.stash.items.len(),
        usize::from(GTA_TRANSPORT_INTEL_CRATES)
    );
    assert!(city.pickup_transport_loot(positions[0]).is_none());
}

#[test]
fn transport_escape_drops_escorts_when_the_wanted_heat_clears() {
    let mut city = GtaState::new();
    assert!(city.spawn_transport());
    city.ambush_transport();
    let escort = *city
        .transport()
        .expect("transport")
        .escorts
        .first()
        .expect("escort");
    assert!(city.cohort(escort).is_some());
    city.wanted.set_stars(0);
    let events = city.tick_transport(2.0, [400.0, 0.0, 400.0], [0.0, 0.0, 0.0], None);
    assert!(events.contains(&GtaEvent::TransportEscaped));
    let transport = city.transport().expect("transport");
    assert_eq!(transport.phase, TransportPhase::Escaped);
    assert!(transport.escorts.is_empty());
    assert!(city.cohort(escort).is_none(), "escorts leave the registry");
}

#[test]
fn transport_snapshot_and_wire_round_trip() {
    let mut city = GtaState::new();
    assert!(city.spawn_transport());
    city.ambush_transport();
    city.open_transport_doors();
    let bundle = city
        .transport()
        .expect("transport")
        .loot
        .iter()
        .find(|loot| loot.kind == TransportLootKind::CashBundle)
        .expect("bundle")
        .pos;
    city.pickup_transport_loot(bundle).expect("pickup");

    let snapshot = city.snapshot();
    let transport = snapshot.transport.expect("transport view");
    assert_eq!(transport.beat_count, 6);
    assert_eq!(transport.doors_max, GTA_TRANSPORT_DOOR_HP);
    assert_eq!(transport.phase, TransportPhase::DoorsOpen);
    assert_eq!(transport.loot_remaining, 5);
    let json = serde_json::to_string(&snapshot).expect("snapshot json");
    let restored: GtaSnapshot = serde_json::from_str(&json).expect("snapshot back");
    assert_eq!(restored, snapshot);

    let net = city.net_state();
    assert_eq!(net.cash, city.cash);
    assert_eq!(net.heat_stars, city.wanted.stars());
    let mut remote = GtaState::new();
    assert!(remote.apply_remote(&net));
    assert_eq!(remote.cash, city.cash);
    assert_eq!(remote.wanted.stars(), city.wanted.stars());
}

// -----------------------------------------------------------------------
// v0.2.4 Workstream C: 420 HP / 420 armour in the GTA sandbox
// -----------------------------------------------------------------------

fn sandbox_player() -> LocalPlayer {
    let mut player = LocalPlayer::new(Vec3::new(0.0, 0.1, -24.0));
    respawn_gta(&mut player, Vec3::new(0.0, 0.1, -24.0));
    player
}

#[test]
fn gta_mode_starts_with_420_hp_and_420_armor() {
    let player = sandbox_player();
    assert_eq!(player.max_hp, 420.0);
    assert_eq!(player.hp, 420.0);
    assert_eq!(player.max_armor, 420.0);
    assert_eq!(player.armor, 420.0);
    assert_eq!(
        GtaSandboxStats::for_mode(GameMode::Gta),
        GtaSandboxStats::SANDBOX
    );
    // The constructor itself stays mode-agnostic: no GTA values leak in.
    let fresh = LocalPlayer::new(Vec3::ZERO);
    assert_eq!((fresh.max_hp, fresh.max_armor), (100.0, 100.0));
}

#[test]
fn gta_respawn_restores_420_armor() {
    let mut player = sandbox_player();
    for _ in 0..3 {
        player.apply_hit(90.0, Vec3::X, crate::player::BodyPart::Thorax, 0.2);
    }
    assert!(player.armor < 420.0, "armour took damage: {}", player.armor);
    assert!(player.hp < 420.0, "HP took damage: {}", player.hp);
    respawn_gta(&mut player, Vec3::new(4.0, 0.1, -20.0));
    assert_eq!(player.max_hp, 420.0);
    assert_eq!(player.hp, 420.0);
    assert_eq!(player.max_armor, 420.0);
    assert_eq!(player.armor, 420.0);
    assert_eq!(player.armor_frac(), 1.0);
    assert_eq!(player.hp_frac(), 1.0);
}

#[test]
fn bomb_mode_keeps_100_hp() {
    let mut player = sandbox_player();
    assert_eq!(player.max_hp, 420.0);
    // GTA -> bomb defusal in the same process must not retain the maxima.
    apply_mode_loadout(&mut player, GameMode::BombDefusal);
    player.respawn(Vec3::ZERO);
    assert_eq!(player.max_hp, 100.0);
    assert_eq!(player.hp, 100.0);
    assert_eq!(player.max_armor, 100.0);
    assert_eq!(player.armor, 100.0);
    for mode in [
        GameMode::Hunt,
        GameMode::GunRace,
        GameMode::CoopSiege,
        GameMode::BombDefusal,
    ] {
        let mut other = LocalPlayer::new(Vec3::ZERO);
        apply_mode_loadout(&mut other, mode);
        other.respawn(Vec3::ZERO);
        assert_eq!(other.max_hp, 100.0, "{mode:?}: HP ceiling");
        assert_eq!(other.max_armor, 100.0, "{mode:?}: armour ceiling");
    }
}

#[test]
fn damage_absorbs_through_420_armor() {
    let mut player = sandbox_player();
    let armor_before = player.armor;
    player.apply_hit(100.0, Vec3::X, crate::player::BodyPart::Thorax, 0.0);
    // A vital hit through intact plate absorbs half the damage, so the
    // 420-point pool outlasts four 100-damage rounds (the 100 baseline dies
    // to roughly two).
    assert!(
        player.hp > 360.0,
        "HP {} should stay above 360 after one 100-damage plate hit",
        player.hp
    );
    assert!(
        player.armor < armor_before,
        "armour must soak the hit: {} -> {}",
        armor_before,
        player.armor
    );
    assert!(player.armor > 300.0, "one hit must not strip 420 armour");
    assert_eq!(
        player.max_armor, 420.0,
        "absorption never changes the ceiling"
    );
    assert_eq!(player.armor_frac(), player.armor / 420.0);
    let mut hp = player.hp;
    for _ in 0..3 {
        player.apply_hit(100.0, Vec3::X, crate::player::BodyPart::Thorax, 0.0);
        assert!(player.hp <= hp, "each hit can only cost HP");
        hp = player.hp;
    }
    assert!(player.hp > 0.0, "420 HP survives four plated vital hits");
}

#[test]
fn hp_and_armor_are_run_state_and_are_never_persisted() {
    // `GtaProfile` is the on-disk shape (`gta_profile.json`); HP/armour are
    // run state and must not appear in it, so a reload can never restore a
    // damaged or inflated pool.
    let profile = GtaProfile::default();
    let json = serde_json::to_value(&profile).expect("profile json");
    let object = json.as_object().expect("profile object");
    for forbidden in ["hp", "max_hp", "armor", "max_armor"] {
        assert!(
            !object.contains_key(forbidden),
            "gta_profile.json must not persist {forbidden}"
        );
    }
}
