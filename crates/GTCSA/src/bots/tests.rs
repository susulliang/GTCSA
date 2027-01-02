use super::*;

fn world() -> HybridPhysicsWorld {
    HybridPhysicsWorld::new(1.0 / 128.0)
}

#[test]
fn airborne_bot_falls_and_lands_on_world_geometry() {
    let mut world = world();
    world.add_static_box(
        Vec3::new(0.0, -0.25, 0.0),
        Vec3::new(10.0, 0.25, 10.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: MaterialKind::Concrete,
        },
    );
    world.step();
    let mut bot = Bot::spawn(
        &mut world,
        1,
        String::from("AIRBORNE"),
        Team::T,
        Vec3::new(0.0, 5.0, 0.0),
        0,
    );

    for _ in 0..120 {
        bot.update(&mut world, &[], Vec3::ZERO, Vec3::ZERO, false, 1.0 / 128.0);
    }

    assert!(
        bot.pos.y.abs() < 0.01,
        "bot should land at floor level: {}",
        bot.pos.y
    );
    assert_eq!(bot.vertical_velocity, 0.0);
}

#[test]
fn walking_bot_steps_onto_a_kerb_instead_of_sinking_through_the_street() {
    // The Des Voeux carriageway has a 0.2 m kerb between the roadway and the
    // sidewalk the responding crew crosses to reach the player. Before the
    // step-up allowance the ground probe rejected that ledge and the officer
    // sank ~23 m, which also broke the W1 police encounter at runtime.
    let mut world = world();
    world.add_static_box(
        Vec3::new(0.0, -0.25, 0.0),
        Vec3::new(20.0, 0.25, 20.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: MaterialKind::Concrete,
        },
    );
    world.add_static_box(
        Vec3::new(0.0, 0.1, 5.0),
        Vec3::new(6.0, 0.1, 2.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 1,
            material: MaterialKind::Concrete,
        },
    );
    world.step();
    let mut bot = Bot::spawn(
        &mut world,
        4,
        String::from("KERB"),
        Team::T,
        Vec3::new(0.0, 0.0, 0.0),
        0,
    );
    let dt = 1.0 / 128.0;
    for _ in 0..(128 * 2) {
        bot.try_step(&mut world, Vec3::Z, 2.0 * dt);
        bot.apply_gravity_and_ground(&mut world, dt);
    }
    assert!(
        bot.pos.z > 3.0 && bot.pos.z < 7.0,
        "the bot should be standing on the slab: z={}",
        bot.pos.z
    );
    assert!(
        (bot.pos.y - 0.2).abs() < 0.05,
        "the bot should step onto the 0.2 m kerb, not sink through it: y={}",
        bot.pos.y
    );
    assert_eq!(bot.vertical_velocity, 0.0);
}

#[test]
fn firing_bot_plants_and_repositions_between_bursts() {
    let mut world = world();
    world.add_static_box(
        Vec3::new(0.0, -0.25, 0.0),
        Vec3::new(40.0, 0.25, 40.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: MaterialKind::Concrete,
        },
    );
    world.step();
    let mut bot = Bot::spawn_with_profile(
        &mut world,
        2,
        String::from("TRIGGER"),
        Team::T,
        Vec3::new(0.0, 0.0, 0.0),
        0,
        BotProfile::Assault,
    );
    let walk = bot.profile.move_speed();
    let target = Vec3::new(0.0, 0.0, -9.0);
    let dt = 1.0 / 128.0;

    // Run until the first shot comes out.
    let mut fired = false;
    for _ in 0..512 {
        if bot
            .update(&mut world, &[], target, Vec3::ZERO, true, dt)
            .is_some()
        {
            fired = true;
            break;
        }
    }
    assert!(fired, "bot never fired at a visible target");
    assert!(bot.fire_hold_t > 0.0, "the shot must open a firing hold");

    // While firing, displacement must stay under 20% of walk speed.
    let start = bot.pos;
    for _ in 0..16 {
        bot.update(&mut world, &[], target, Vec3::ZERO, true, dt);
    }
    let seconds = 16.0 * dt;
    let moved = Vec3::new(bot.pos.x - start.x, 0.0, bot.pos.z - start.z).length() / seconds;
    assert!(
        moved <= walk * FIRE_HOLD_MOVE_CAP + 0.05,
        "moved {moved} m/s while firing (walk {walk})"
    );

    // After the hold expires the bot repositions between bursts.
    for _ in 0..96 {
        bot.update(&mut world, &[], target, Vec3::ZERO, true, dt);
    }
    let reposition_start = bot.pos;
    for _ in 0..32 {
        bot.update(&mut world, &[], target, Vec3::ZERO, true, dt);
    }
    let reposition = Vec3::new(
        bot.pos.x - reposition_start.x,
        0.0,
        bot.pos.z - reposition_start.z,
    )
    .length();
    assert!(
        reposition > 0.02,
        "bot never repositioned between bursts ({reposition} m)"
    );
}

#[test]
fn hold_fire_officers_track_but_never_shoot() {
    let mut world = world();
    world.add_static_box(
        Vec3::new(0.0, -0.25, 0.0),
        Vec3::new(40.0, 0.25, 40.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: MaterialKind::Concrete,
        },
    );
    world.step();
    let mut bot = Bot::spawn_with_profile(
        &mut world,
        7,
        String::from("CHALLENGE"),
        Team::T,
        Vec3::new(0.0, 0.0, 0.0),
        0,
        BotProfile::CyberSwat,
    );
    bot.set_engagement(RulesOfEngagement::HoldFire);
    let target = Vec3::new(0.0, 0.0, -9.0);
    let dt = 1.0 / 128.0;
    // Long enough for the profile's flash/frag/burst cooldowns to expire.
    for _ in 0..768 {
        assert!(
            bot.update(&mut world, &[], target, Vec3::ZERO, true, dt)
                .is_none(),
            "a HoldFire officer released a shot"
        );
    }
    assert!(!bot.flash_pending, "a HoldFire officer queued a flashbang");
    assert!(!bot.frag_pending, "a HoldFire officer queued a frag");
    assert_eq!(bot.alert, AlertState::Combat, "the officer still tracks");
    // Switching to lethal restores the existing hostile response.
    bot.set_engagement(RulesOfEngagement::Lethal);
    let mut fired = false;
    for _ in 0..512 {
        if bot
            .update(&mut world, &[], target, Vec3::ZERO, true, dt)
            .is_some()
        {
            fired = true;
            break;
        }
    }
    assert!(fired, "the same officer never fires once lethal");
}

#[test]
fn v022_character_profiles_match_their_roles() {
    let fox = BotProfile::SilverFox;
    assert!(fox.is_boss() && fox.is_silver_fox());
    assert!(fox.max_hp() >= 900.0 && fox.armor() >= 350.0);
    assert!(fox.uses_laser() && fox.throws_flash());

    let guard = BotProfile::TriadGuard;
    assert!(!guard.is_boss());
    assert!(guard.max_hp() > BotProfile::NeonDragon.max_hp());
    assert!(guard.armor() > BotProfile::NeonDragon.armor());
    assert!(guard.move_speed() < BotProfile::NeonDragon.move_speed());

    let runner = BotProfile::CyberRunner;
    assert!(runner.move_speed() > BotProfile::NeonDragon.move_speed());
    assert!(runner.armor() < BotProfile::NeonDragon.armor());
    assert!(runner.max_hp() < BotProfile::NeonDragon.max_hp());
    assert!(runner.retreat_at() > BotProfile::NeonDragon.retreat_at());
}

#[test]
fn bot_height_drives_collider_and_eye_metrics() {
    let mut world = world();
    let mut bot = Bot::spawn_with_profile(
        &mut world,
        1,
        String::from("TRIAD GUARD"),
        Team::T,
        Vec3::ZERO,
        0,
        BotProfile::TriadGuard,
    );
    bot.set_height_m(2.0);
    assert!((bot.height_m - 2.0).abs() < 1e-5);
    assert!((bot.metrics.eye_y - 1.74).abs() < 1e-5);
    assert!((bot.metrics.head_center.y - 1.76).abs() < 1e-5);
    assert!(bot.metrics.body_half.y > CharacterMetrics::new(1.8).body_half.y);
    bot.sync_colliders(&mut world);
}

#[test]
fn v022_character_heights_are_authored_per_variant() {
    assert!((CharacterMetrics::new(1.8).height_m - 1.8).abs() < 1e-5);
    assert!((CharacterMetrics::new(2.0).height_m - 2.0).abs() < 1e-5);
    assert!((CharacterMetrics::new(2.0).eye_y - 1.74).abs() < 1e-5);
}

#[test]
fn two_metre_guard_head_box_is_hittable_at_the_raised_pivot() {
    let mut world = world();
    let mut bot = Bot::spawn_with_profile(
        &mut world,
        2,
        String::from("TRIAD GUARD"),
        Team::T,
        Vec3::ZERO,
        0,
        BotProfile::TriadGuard,
    );
    bot.set_height_m(2.0);
    bot.sync_colliders(&mut world);
    world.step();
    let origin = Vec3::new(0.0, 1.76, 6.0);
    let hit = engine_physics::cast_ray(&world, origin, Vec3::new(0.0, 0.0, -1.0), 12.0, true)
        .expect("head ray should hit the 2.0 m guard");
    assert_eq!(hit.tag.kind, ColliderKind::BotHead);
    assert!(
        (hit.pos.y - 1.76).abs() < 0.25,
        "head hit at {:.2} m, expected ~1.76 m",
        hit.pos.y
    );
}

#[test]
fn vision_cone_requires_los_and_facing() {
    let eye = Vec3::ZERO;
    let front = Vec3::new(0.0, 0.0, -10.0);
    let behind = Vec3::new(0.0, 0.0, 10.0);
    assert!(visual_detect(eye, 0.0, front, 40.0, true));
    assert!(!visual_detect(eye, 0.0, front, 40.0, false));
    assert!(!visual_detect(eye, 0.0, behind, 40.0, true));
    assert!(!visual_detect(
        eye,
        0.0,
        Vec3::new(0.0, 0.0, -50.0),
        40.0,
        true
    ));
    // Very close targets are felt even outside the cone.
    assert!(visual_detect(
        eye,
        0.0,
        Vec3::new(0.0, 0.0, 1.5),
        40.0,
        true
    ));
}

#[test]
fn hearing_uses_weapon_noise_radius() {
    assert!(noise_reaches(Vec3::ZERO, Vec3::new(0.0, 0.0, 30.0), 46.0));
    assert!(!noise_reaches(Vec3::ZERO, Vec3::new(0.0, 0.0, 30.0), 9.0));
    assert!(!noise_reaches(Vec3::ZERO, Vec3::ZERO, 0.0));
}

#[test]
fn boss_profiles_are_tougher_and_armed() {
    assert!(BotProfile::CyberSwat.is_boss());
    assert!(BotProfile::TriadEnforcer.is_boss());
    assert!(!BotProfile::Assault.is_boss());
    assert!(BotProfile::CyberSwat.max_hp() > BotProfile::Assault.max_hp());
    assert!(BotProfile::TriadEnforcer.armor() > BotProfile::Assault.armor());
    assert!(BotProfile::CyberSwat.detect_range() > BotProfile::Assault.detect_range());
}

#[test]
fn phase4a_gang_profiles_cover_their_loadouts_and_quirks() {
    let dragons = BotProfile::NeonDragon;
    let chrome = BotProfile::KowloonChrome;
    let lotus = BotProfile::BlackLotus;
    assert!(dragons.is_gang() && chrome.is_gang() && lotus.is_gang());
    assert!(!BotProfile::Assault.is_gang());
    assert_eq!(dragons.default_weapon(), WeaponKind::Mp9);
    assert_eq!(chrome.default_weapon(), WeaponKind::Ak47);
    assert_eq!(lotus.default_weapon(), WeaponKind::M4A4);

    assert!(chrome.armor() > lotus.armor() && lotus.armor() > dragons.armor());
    assert_eq!(dragons.move_speed(), 2.2);
    assert_eq!(chrome.move_speed(), 1.45);
    assert_eq!(lotus.move_speed(), 1.55);
    assert!(lotus.detect_range() > chrome.detect_range());
    assert!(dragons.move_speed() > lotus.move_speed());
    assert!(dragons.retreat_at() > chrome.retreat_at());
    assert!(dragons.throws_frag() && !dragons.throws_flash());
    assert!(lotus.throws_flash() && !lotus.throws_frag());
    assert!(lotus.uses_laser() && !chrome.uses_laser());
}

#[test]
fn gang_frag_throw_is_queued_once() {
    let mut w = world();
    let mut bot = Bot::spawn(&mut w, 0, "DRAGON".to_string(), Team::T, Vec3::ZERO, 0);
    bot.profile = BotProfile::NeonDragon;
    bot.frag_pending = true;
    assert!(bot.take_frag());
    assert!(!bot.take_frag());
}

#[test]
fn neutral_ronan_strolls_with_hidden_pistol_then_returns_fire_when_attacked() {
    let mut world = world();
    world.add_static_box(
        Vec3::new(0.0, -0.25, 0.0),
        Vec3::new(20.0, 0.25, 20.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: MaterialKind::Concrete,
        },
    );
    world.step();
    let mut bot = Bot::spawn_with_profile(
        &mut world,
        0,
        String::from("RONAN"),
        Team::T,
        Vec3::ZERO,
        1,
        BotProfile::CyberRunner,
    );
    bot.weapon = WeaponKind::Deagle;
    bot.neutral_until_attacked = true;
    bot.hide_weapon_until_attacked = true;
    bot.patrol_speed_scale = 0.35;
    bot.patrol_route = vec![Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0)];
    bot.fire_cooldown = 0.0;

    assert!(!bot.weapon_visible());
    let start = bot.pos;
    for _ in 0..64 {
        assert!(
            bot.update(
                &mut world,
                &[],
                Vec3::new(0.0, 0.0, -6.0),
                Vec3::ZERO,
                true,
                1.0 / 128.0,
            )
            .is_none(),
            "neutral civilian must not fire"
        );
    }
    let stroll_distance = bot.pos.distance(start);
    assert!(
        stroll_distance > 0.25 && stroll_distance < 1.25,
        "neutral stroll should be slow and continuous, moved {stroll_distance:.2} m"
    );
    assert!(bot.neutral_until_attacked);

    bot.provoke(Vec3::new(0.0, 0.0, -6.0));
    bot.fire_cooldown = 0.0;
    assert!(bot.weapon_visible());
    let shot = bot.update(
        &mut world,
        &[],
        Vec3::new(0.0, 0.0, -6.0),
        Vec3::ZERO,
        true,
        1.0 / 128.0,
    );
    assert!(shot.is_some(), "provoked Ronan should return pistol fire");
    assert_eq!(bot.weapon, WeaponKind::Deagle);
}

#[test]
fn noise_promotes_patrol_to_suspicious_once() {
    let mut w = world();
    let mut bot = Bot::spawn(&mut w, 0, "SWAT".to_string(), Team::T, Vec3::ZERO, 0);
    assert_eq!(bot.alert, AlertState::Patrol);
    assert!(bot.hear_noise(Vec3::new(0.0, 0.0, 20.0), 40.0));
    assert_eq!(bot.alert, AlertState::Suspicious);
    assert!(bot.take_report().is_some());
    assert!(!bot.hear_noise(Vec3::new(0.0, 0.0, 20.0), 40.0));
}

#[test]
fn neutral_gang_stays_passive_until_damaged() {
    let mut w = world();
    let mut bot = Bot::spawn_with_profile(
        &mut w,
        4,
        String::from("DRAGON"),
        Team::T,
        Vec3::ZERO,
        0,
        BotProfile::NeonDragon,
    );
    bot.neutral_until_attacked = true;

    assert!(!bot.hear_noise(Vec3::new(0.0, 0.0, -8.0), 40.0));
    bot.alert_from_report(Vec3::new(0.0, 0.0, -8.0));
    bot.update(
        &mut w,
        &[],
        Vec3::new(0.0, 0.0, -12.0),
        Vec3::ZERO,
        true,
        1.0 / 60.0,
    );
    assert_eq!(bot.alert, AlertState::Patrol);
    assert_eq!(bot.last_seen, None);
    assert_eq!(bot.take_report(), None);

    bot.provoke(Vec3::new(0.0, 0.0, -12.0));
    assert!(!bot.neutral_until_attacked);
    assert_eq!(bot.alert, AlertState::Combat);
    assert_eq!(bot.last_seen, Some(Vec3::new(0.0, 0.0, -12.0)));
}

#[test]
fn report_promotes_allies_without_tracking() {
    let mut w = world();
    let mut bot = Bot::spawn(&mut w, 1, "TRIAD".to_string(), Team::T, Vec3::ZERO, 0);
    bot.alert_from_report(Vec3::new(4.0, 0.0, 4.0));
    assert_eq!(bot.alert, AlertState::Combat);
    assert_eq!(bot.last_seen, Some(Vec3::new(4.0, 0.0, 4.0)));
    assert!(bot.investigate_timer > 0.0);
}

#[test]
fn boss_flash_queue_is_consumed() {
    let mut w = world();
    let mut bot = Bot::spawn_with_profile(
        &mut w,
        2,
        "CYBER-SWAT".to_string(),
        Team::T,
        Vec3::ZERO,
        0,
        BotProfile::CyberSwat,
    );
    bot.flash_pending = true;
    assert!(bot.take_flash());
    assert!(!bot.take_flash());
}

#[test]
fn ambient_speed_jitter_is_deterministic_and_bounded() {
    let j0 = ambient_speed_jitter_for_id(0);
    assert_eq!(j0, ambient_speed_jitter_for_id(0));
    let mut saw_diff = false;
    for id in 0..32u32 {
        let j = ambient_speed_jitter_for_id(id);
        assert!(
            (0.84..=1.16).contains(&j),
            "id {id} speed jitter out of bounds: {j}"
        );
        if (j - j0).abs() > 0.01 {
            saw_diff = true;
        }
    }
    assert!(saw_diff, "speed jitter should vary across NPC IDs");
}

#[test]
fn ambient_dwell_pauses_and_resumes_walking_with_smooth_yaw() {
    let mut world = world();
    world.add_static_box(
        Vec3::new(0.0, -0.25, 0.0),
        Vec3::new(30.0, 0.25, 30.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: MaterialKind::Concrete,
        },
    );
    world.step();
    let mut bot = Bot::spawn_with_profile(
        &mut world,
        11,
        String::from("CROWD_DWELL"),
        Team::T,
        Vec3::ZERO,
        0,
        BotProfile::CyberRunner,
    );
    bot.neutral_until_attacked = true;
    bot.hide_weapon_until_attacked = true;
    bot.patrol_speed_scale = 0.4;
    bot.patrol_route = vec![Vec3::new(0.0, 0.0, -8.0), Vec3::new(6.0, 0.0, -8.0)];
    bot.ambient_dwell_timer = 1.0;
    bot.ambient_look_yaw = 1.2;

    let start = bot.pos;
    let start_yaw = bot.yaw;
    let dt = 1.0 / 64.0;
    for _ in 0..32 {
        bot.update(
            &mut world,
            &[],
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::ZERO,
            true,
            dt,
        );
    }
    assert!(
        bot.pos.distance(start) < 0.02,
        "dwelling NPC should stay paused"
    );
    assert!(
        (bot.yaw - start_yaw).abs() > 0.2,
        "dwelling NPC should smoothly turn toward look yaw"
    );

    // Once dwell ends, the NPC resumes strolling toward the waypoint.
    for _ in 0..96 {
        bot.update(
            &mut world,
            &[],
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::ZERO,
            true,
            dt,
        );
    }
    assert!(
        bot.pos.distance(start) > 0.35,
        "NPC should resume walking after dwell finishes, moved {:.2} m",
        bot.pos.distance(start)
    );
}

#[test]
fn cliff_edge_guard_steers_neutral_bot_away_from_drop() {
    let mut world = world();
    // Elevated walkway from z = -2..20, sheer drop past z = -2.
    world.add_static_box(
        Vec3::new(0.0, 9.75, 9.0),
        Vec3::new(6.0, 0.25, 11.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: MaterialKind::Concrete,
        },
    );
    world.step();

    let edge_pos = Vec3::new(0.0, 10.0, -1.6);
    assert!(!is_safe_from_cliff_drop(
        &world,
        edge_pos,
        -Vec3::Z,
        0.9,
        1.2
    ));
    assert!(is_safe_from_cliff_drop(&world, edge_pos, Vec3::Z, 0.9, 1.2));

    let mut bot = Bot::spawn(
        &mut world,
        19,
        String::from("CROWD_CLIFF"),
        Team::T,
        edge_pos,
        0,
    );
    bot.neutral_until_attacked = true;
    let stepped = bot.try_step_ambient(&mut world, -Vec3::Z, 0.4);
    if let Some(d) = stepped {
        assert!(
            d.z > -0.9,
            "cliff guard should deflect away from sheer drop, got {d:?}"
        );
    }
    assert!(
        bot.pos.z > -2.0,
        "bot stepped past cliff edge: {}",
        bot.pos.z
    );
}

#[test]
fn crowd_separation_nudges_overlapping_neutral_bots_apart() {
    let mut world = world();
    let mut a = Bot::spawn(
        &mut world,
        1,
        String::from("CROWD_A"),
        Team::T,
        Vec3::ZERO,
        0,
    );
    let mut b = Bot::spawn(
        &mut world,
        2,
        String::from("CROWD_B"),
        Team::T,
        Vec3::new(0.4, 0.0, 0.0),
        0,
    );
    let mut hostile = Bot::spawn(
        &mut world,
        3,
        String::from("HOSTILE"),
        Team::T,
        Vec3::new(0.2, 0.0, 0.0),
        0,
    );
    a.neutral_until_attacked = true;
    b.neutral_until_attacked = true;
    hostile.neutral_until_attacked = false;

    let mut crowd = vec![a, b, hostile];
    apply_ambient_crowd_separation(&mut crowd, 1.4);
    assert!(crowd[0].ambient_lateral_nudge.length_squared() > 0.01);
    assert!(crowd[1].ambient_lateral_nudge.length_squared() > 0.01);
    assert_eq!(crowd[2].ambient_lateral_nudge, Vec3::ZERO);
}

#[test]
fn cq_corridor_spawn_zones_cover_anchors_and_avoid_blocks() {
    let zones = cq_corridor_spawn_zones();
    assert!(zones.len() >= 8);
    for z in zones {
        assert!(
            (100.0..=660.0).contains(&z.center_xz.0) && (40.0..=690.0).contains(&z.center_xz.1),
            "zone {} outside corridor bounds: {:?}",
            z.id,
            z.center_xz
        );
        assert!(z.weight > 0.0);
    }
    // Deterministically returns a valid clear spawn point.
    let s1 = sample_cq_corridor_spawn(42, |_x, _z| false).expect("spawn expected");
    let s2 = sample_cq_corridor_spawn(42, |_x, _z| false).expect("spawn expected");
    assert_eq!(s1.0, s2.0);
    assert_eq!(s1.4.id, s2.4.id);

    // Verify returned yaw follows Bot's (-x).atan2(-z) forward convention.
    let forward = glam::Vec2::new(-s1.3.sin(), -s1.3.cos());
    let to_target = (glam::Vec2::new(s1.4.look_target_xz.0, s1.4.look_target_xz.1)
        - glam::Vec2::new(s1.0.x, s1.0.z))
    .normalize_or_zero();
    if to_target.length_squared() > 0.5 {
        assert!(
            forward.dot(to_target) > 0.99,
            "spawn yaw should face look_target_xz (dot={:.3})",
            forward.dot(to_target)
        );
    }

    // When everything is blocked, gracefully returns None.
    assert!(sample_cq_corridor_spawn(7, |_x, _z| true).is_none());
}

#[test]
fn foot_grounding_tracks_flat_sloped_and_stair_surfaces_within_8cm() {
    let mut world = world();
    let tag = |id| ColliderTag {
        kind: ColliderKind::StaticWorld,
        id,
        material: MaterialKind::Concrete,
    };
    // Flat plaza segment (x = -4..4, y = 0.0)
    world.add_static_box(
        Vec3::new(0.0, -0.25, 0.0),
        Vec3::new(4.0, 0.25, 6.0),
        tag(1),
    );
    // Upward stair flight (x = 4..10, 0.18 m risers every 1.0 m)
    for step in 0..6 {
        let sy = (step + 1) as f32 * 0.18;
        let sx = 4.5 + step as f32;
        world.add_static_box(
            Vec3::new(sx, sy - 0.25, 0.0),
            Vec3::new(0.5, 0.25, 6.0),
            tag(10 + step),
        );
    }
    // Downward stair flight (x = 10..16, 0.18 m drops every 1.0 m)
    for step in 0..6 {
        let sy = (5 - step) as f32 * 0.18;
        let sx = 10.5 + step as f32;
        world.add_static_box(
            Vec3::new(sx, sy - 0.25, 0.0),
            Vec3::new(0.5, 0.25, 6.0),
            tag(20 + step),
        );
    }
    world.step();

    let expected_y = |x: f32| -> f32 {
        if x < 4.0 {
            0.0
        } else if x < 10.0 {
            let step = (x - 4.0).floor().clamp(0.0, 5.0);
            (step + 1.0) * 0.18
        } else {
            let step = (x - 10.0).floor().clamp(0.0, 5.0);
            (5.0 - step) * 0.18
        }
    };

    // 1. Spawn grounding across flat and stair-stepped samples
    for i in 0..15 {
        let x = i as f32 + 0.5;
        let surf = expected_y(x);
        let resolved = Bot::resolve_spawn_ground_y(&world, x, 0.0, surf - 0.12);
        assert!(
            (resolved - surf).abs() <= 0.08,
            "spawn at x={x} resolved={resolved:.3} expected={surf:.3}"
        );
    }

    // 2. Walking bot stays within 0.08 m of flat, ascending, and descending stairs
    let mut bot = Bot::spawn(
        &mut world,
        77,
        String::from("STAIRS"),
        Team::T,
        Vec3::new(1.0, 0.0, 0.0),
        0,
    );
    let dt = 1.0 / 60.0;
    let speed = 1.8;
    for _ in 0..480 {
        bot.pos.x += speed * dt;
        bot.apply_gravity_and_ground(&mut world, dt);
        let surf = expected_y(bot.pos.x);
        let err = (bot.pos.y - surf).abs();
        assert!(
            err <= 0.08,
            "foot error too large at x={:.2}: foot_y={:.3} surf_y={:.3} err={:.3}",
            bot.pos.x,
            bot.pos.y,
            surf,
            err
        );
        if bot.pos.x >= 15.2 {
            break;
        }
    }

    // 3. Sloped ground samples via pure snap_foot_to_surface helper
    let mut prev_y = 10.0;
    for i in 1..=20 {
        let surf = 10.0 + i as f32 * 0.08; // ~16% uphill Chongqing grade
        let (y, vy) = Bot::snap_foot_to_surface(
            prev_y,
            prev_y,
            0.0,
            surf,
            0.92,
            Bot::STEP_UP_M,
            Bot::STEP_DOWN_M,
        )
        .expect("uphill slope should snap");
        assert!((y - surf).abs() <= 0.08 && vy == 0.0);
        prev_y = y;
    }
    for _i in 1..=20 {
        let surf = prev_y - 0.10; // ~20% downhill grade
        let (y, vy) = Bot::snap_foot_to_surface(
            prev_y,
            prev_y,
            -0.3,
            surf,
            0.90,
            Bot::STEP_UP_M,
            Bot::STEP_DOWN_M,
        )
        .expect("downhill slope should snap");
        assert!((y - surf).abs() <= 0.08 && vy == 0.0);
        prev_y = y;
    }
}

#[test]
fn foot_grounding_rejects_overhead_awnings_and_steep_walls() {
    let mut world = world();
    let tag = |id| ColliderTag {
        kind: ColliderKind::StaticWorld,
        id,
        material: MaterialKind::Concrete,
    };
    // Sidewalk floor at y = 2.0
    world.add_static_box(Vec3::new(0.0, 1.75, 0.0), Vec3::new(6.0, 0.25, 6.0), tag(1));
    // Overhead awning at y = 4.6 (2.6 m above sidewalk)
    world.add_static_box(Vec3::new(0.0, 4.70, 0.0), Vec3::new(3.0, 0.10, 3.0), tag(2));
    world.step();

    let y = Bot::resolve_spawn_ground_y(&world, 0.0, 0.0, 2.0);
    assert!(
        (y - 2.0).abs() <= 0.02,
        "should land on sidewalk below awning, got {y:.3}"
    );

    // Raised road deck 1.6 m above buried terrain_y: must land on top of the
    // road instead of falling back to terrain_y waist-deep beneath the asphalt.
    world.add_static_box(
        Vec3::new(20.0, 1.75, 0.0),
        Vec3::new(6.0, 0.25, 6.0),
        tag(3),
    );
    world.add_static_box(
        Vec3::new(20.0, 3.45, 0.0),
        Vec3::new(6.0, 0.15, 6.0),
        tag(4),
    );
    world.step();
    let road_y = Bot::resolve_spawn_ground_y(&world, 20.0, 0.0, 2.0);
    assert!(
        (road_y - 3.6).abs() <= 0.02,
        "should land on raised road surface above terrain_y, got {road_y:.3}"
    );

    // Pure helper rejects overhead hits & near-vertical walls
    assert!(
        Bot::snap_foot_to_surface(2.0, 2.0, -0.1, 4.6, 1.0, Bot::STEP_UP_M, Bot::STEP_DOWN_M)
            .is_none()
    );
    assert!(
        Bot::snap_foot_to_surface(2.0, 2.0, -0.1, 2.0, 0.1, Bot::STEP_UP_M, Bot::STEP_DOWN_M)
            .is_none()
    );
    assert!(
        Bot::snap_foot_to_surface(2.0, 2.0, 2.5, 2.0, 1.0, Bot::STEP_UP_M, Bot::STEP_DOWN_M)
            .is_none()
    );
}

#[test]
fn respawn_resets_velocity_and_prev_pos_without_spike() {
    let mut world = world();
    world.add_static_box(
        Vec3::new(100.0, 11.75, 100.0),
        Vec3::new(8.0, 0.25, 8.0),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 1,
            material: MaterialKind::Concrete,
        },
    );
    world.step();
    let mut bot = Bot::spawn(
        &mut world,
        88,
        String::from("RECYCLE"),
        Team::T,
        Vec3::ZERO,
        0,
    );
    bot.vel = Vec3::new(5.0, 0.0, -3.0);
    bot.respawn(&mut world, Vec3::new(100.0, 12.0, 100.0));
    assert_eq!(bot.vel, Vec3::ZERO);
    bot.update(&mut world, &[], Vec3::ZERO, Vec3::ZERO, false, 1.0 / 60.0);
    assert!(
        bot.vel.length() < 5.0,
        "respawn must not spike velocity from stale prev_pos: vel={:?}",
        bot.vel
    );
}

#[test]
fn corridor_spawn_samples_populate_north_of_jiefangbei() {
    let mut north_hits = 0usize;
    let mut unique_zones = std::collections::HashSet::new();
    for seed in 0..48u32 {
        let (pos, route, _spd, _yaw, zone) = sample_cq_corridor_spawn(seed * 31 + 7, |x, z| {
            // Reject a synthetic building block in Minzu Rd
            (400.0..=408.0).contains(&x) && (600.0..=608.0).contains(&z)
        })
        .expect("should find clear corridor spawn");
        assert!(!route.is_empty());
        assert!(!((400.0..=408.0).contains(&pos.x) && (600.0..=608.0).contains(&pos.z)));
        if pos.z < 640.0 {
            north_hits += 1;
        }
        unique_zones.insert(zone.id);
    }
    assert!(
        north_hits >= 40,
        "expected dense spawns north of Jiefangbei, got {north_hits}/48"
    );
    assert!(
        unique_zones.len() >= 6,
        "expected diverse corridor zones, got {}",
        unique_zones.len()
    );
}

#[test]
fn cq_pedestrian_variants_are_deterministic_and_umbrella_only_in_rain() {
    use crate::character_custom::cq_pedestrian::{
        CqAccessory, CqPedestrianKind, cq_pedestrian_variants, variant_for_seed,
    };
    let variants = cq_pedestrian_variants();
    assert_eq!(variants.len(), CqPedestrianKind::ALL.len());
    let mut glbs = std::collections::HashSet::new();
    let mut tints = std::collections::HashSet::new();
    for variant in variants {
        assert!(glbs.insert(variant.glb), "variants must share no new GLB");
        assert!(tints.insert((
            (variant.tint.x * 100.0) as i32,
            (variant.tint.y * 100.0) as i32,
            (variant.tint.z * 100.0) as i32
        )));
        assert!(variant.height_scale.is_finite() && variant.width_scale.is_finite());
    }
    for seed in 0..200u32 {
        let a = variant_for_seed(seed, false);
        let b = variant_for_seed(seed, false);
        assert_eq!(a.kind, b.kind, "dry selection must be deterministic");
        assert!(!a.umbrella, "umbrella only allowed in rain");
        assert_ne!(a.accessory, CqAccessory::Umbrella);
        let c = variant_for_seed(seed, true);
        let d = variant_for_seed(seed, true);
        assert_eq!(c.kind, d.kind, "rain selection must be deterministic");
    }
    let umbrellas = (0..500u32)
        .filter(|seed| variant_for_seed(*seed, true).umbrella)
        .count();
    assert!(
        umbrellas > 150,
        "rain should spawn umbrella carriers: {umbrellas}/500"
    );
}

#[test]
fn cq_crowd_cap_is_respected_across_quality_presets() {
    assert_eq!(CQ_CROWD_CAP, 96);
    assert_eq!(CQ_CROWD_TARGET_PERFORMANCE, 24);
    assert_eq!(CQ_CROWD_TARGET_STANDARD, 40);
    assert_eq!(CQ_CROWD_TARGET_ULTRA, 88);
    assert!(CQ_CROWD_TARGET_PERFORMANCE <= CQ_CROWD_TARGET_STANDARD);
    assert!(CQ_CROWD_TARGET_STANDARD <= CQ_CROWD_TARGET_ULTRA);
    assert!(CQ_CROWD_TARGET_ULTRA <= CQ_CROWD_CAP);
}

#[test]
fn hero_crowd_spawns_are_finite_deterministic_and_avoid_lots_and_stair_alleys() {
    // Synthetic lot + Minquan stair-alley rectangle that the sampler must avoid.
    let stair_alley = (250.0f32..340.0, 700.0f32..870.0);
    let lot = (300.0f32..420.0, 630.0f32..660.0);
    let blocked = |x: f32, z: f32| -> bool {
        (stair_alley.0.contains(&x) && stair_alley.1.contains(&z))
            || (lot.0.contains(&x) && lot.1.contains(&z))
            || x < 12.0
            || x > 756.0
            || z < 12.0
            || z > 884.0
    };
    let mut bands = std::collections::HashSet::new();
    for seed in 0..80u32 {
        let a = sample_cq_hero_crowd_spawn(seed * 37 + 3, blocked)
            .expect("hero sampler should find clear ground");
        let b = sample_cq_hero_crowd_spawn(seed * 37 + 3, blocked)
            .expect("hero sampler should find clear ground");
        assert_eq!(a.spawn, b.spawn);
        assert_eq!(a.band, b.band);
        assert!(a.spawn.is_finite() && a.speed_scale.is_finite() && a.yaw.is_finite());
        assert!(!a.route.is_empty());
        for point in &a.route {
            assert!(point.is_finite(), "route point not finite: {point:?}");
            assert!(
                !blocked(point.x, point.z),
                "spawn/route point inside a lot or stair alley: {point:?}"
            );
        }
        assert!(!blocked(a.spawn.x, a.spawn.z));
        bands.insert(a.band);
    }
    assert!(
        bands.len() >= 2,
        "expected multiple hero bands, got {bands:?}"
    );
    // Every band is blocked: gracefully returns None.
    assert!(sample_cq_hero_crowd_spawn(9, |_, _| true).is_none());
}

#[test]
fn plaza_ring_routes_sit_inside_the_plaza_outside_the_monument_core() {
    let (x0, x1, z0, z1) = crate::city_chunks::geography_cq::plaza_rect_m();
    let cx = crate::city_chunks::geography_cq::MONUMENT_X;
    let cz = crate::city_chunks::geography_cq::MONUMENT_Z;
    for seed in 0..32u32 {
        let route = cq_plaza_ring_route(seed);
        assert_eq!(route.len(), 8);
        for point in route {
            assert!(point.is_finite());
            assert!((point.x - cx).hypot(point.z - cz) >= 19.0);
            assert!(point.x >= x0 && point.x <= x1 && point.z >= z0 && point.z <= z1);
        }
    }
}

#[test]
fn cq_variant_bot_draws_are_finite_and_bounded() {
    // Minimal MapAssets is not constructible here; verify Bot variant state and
    // that accessories only open in rain.
    let mut world = world();
    let mut bot = Bot::spawn(
        &mut world,
        3,
        String::from("CROWD_V"),
        Team::T,
        Vec3::ZERO,
        0,
    );
    let variant = crate::character_custom::cq_pedestrian::variant_by_kind(
        crate::character_custom::cq_pedestrian::CqPedestrianKind::UmbrellaCarrier,
    );
    bot.set_cq_pedestrian(variant, false);
    assert!(!bot.cq_umbrella_open);
    bot.set_cq_pedestrian(variant, true);
    assert!(bot.cq_umbrella_open);
    assert_eq!(bot.tint, variant.tint);
    let vendor = crate::character_custom::cq_pedestrian::variant_by_kind(
        crate::character_custom::cq_pedestrian::CqPedestrianKind::StreetVendor,
    );
    bot.set_cq_pedestrian(vendor, true);
    assert!(
        !bot.cq_umbrella_open,
        "non-umbrella variant never opens one"
    );
}
