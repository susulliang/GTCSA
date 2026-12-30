# Pre-release GTA City Patch Plan

> **Audience:** Autonomous implementation swarm
> **Baseline:** Current `main` at v0.2.4 prerelease (`ddec5d9`)
> **Scope:** Address eight reported GTA/city issues before release. This is an implementation plan, not a claim that the listed root causes have all been reproduced. Preserve existing v0.2.4 behavior outside these fixes.

## 1. Goals and execution rules

### User-visible goals

1. A few shots do not immediately produce wanted stars; sustained, witnessed crimes still escalate.
2. Taxis and trams maintain physical separation and do not visibly pass through one another.
3. The generated city beyond the hero area reads as a connected, dense, layered city, with distinct districts and landmarks rather than isolated buildings.
4. Ordinary bullet impacts on surfaces do not produce a ringing/whining sound.
5. Police vehicles remain present and stable as the player approaches them.
6. Low-heat police response escalates through approach, verbal challenge and arrest before resorting to lethal combat. Violence or flight can trigger a different response.
7. Storefronts do not show repeated/overlapping signs on the same shopfront.
8. Intermittent 5–10 FPS drops are captured, attributed to a subsystem, and fixed or explicitly release-blocked if not understood.

### Swarm contract

- Start with a short baseline/reproduction pass. Record a seed, location, wanted level, traffic/city state, quality preset and steps to reproduce for every issue that can be reproduced.
- Each workstream owns its listed files exclusively. Agents must request a coordinator-approved handoff before editing another workstream's files.
- `crates/GTCSA/src/main.rs` is the integration choke point. Only the Integration Owner may edit it. Other agents expose module APIs, events or counters and provide a proposed call-site change in their handoff.
- Do not change generated world outputs by hand. When a city input changes, regenerate it with the existing toolchain and run its determinism/check mode.
- Keep fixes scoped. Do not reduce city content, disable all surface audio, remove traffic, or make police universally passive to hide symptoms.
- No version bump, tag or release publication is included. Release remains a separate decision.

| Workstream | Owner | Exclusive write set | Depends on |
|---|---|---|---|
| W0 — Baseline, profiler and integration | QA/Performance Lead | New `crates/GTCSA/src/perf_diagnostics.rs`; `crates/GTCSA/src/main.rs`; performance test/benchmark scripts under `tools/` | None; starts first |
| W1 — Wanted heat and police conduct | Gameplay/AI Lead | `crates/GTCSA/src/modes/gta.rs`; `crates/GTCSA/src/police_response.rs`; `crates/GTCSA/src/bots.rs` | W0 baseline; W5 interface for stable police-car lifecycle |
| W2 — Traffic separation | Traffic/Physics Lead | `crates/GTCSA/src/metamap/traffic_ai.rs`; `crates/GTCSA/src/vehicles/physics.rs`; `crates/GTCSA/src/vehicles/mod.rs` | W0 baseline |
| W3 — Generated city density and composition | World Lead | `crates/GTCSA/src/city_chunks/district_plan.rs`; approved lot/layout source data and regenerated outputs in `assets/maps/hk_downtown/` | W0 baseline |
| W4 — Surface impact audio | Audio Lead | `crates/GTCSA/src/ballistics.rs`; `crates/GTCSA/src/vehicles/prop_impact.rs`; `crates/engine_audio/src/system.rs` only if needed | W0 baseline |
| W5 — Police vehicle persistence | Vehicle Lead | `crates/GTCSA/src/vehicles/registry.rs`; vehicle lifecycle tests in `crates/GTCSA/src/vehicles/` | W0 baseline |
| W6 — Storefront sign de-duplication | Environment Lead | `crates/GTCSA/src/city_chunks/frontage.rs`; `crates/GTCSA/src/city_chunks/archetypes.rs` | W0 baseline |
| W7 — Integration and release QA | Integration Owner / Release QA | Test fixtures and QA reports under `tools/` or `roadmaps/`; no additional runtime source ownership | All workstream handoffs |

W0 integrates module APIs into `main.rs`, including W1/W2/W4/W5 hooks. Other workstreams must not make opportunistic edits to that file. If W0 needs a change to a file outside its ownership, it coordinates a focused patch with that file's owner.

**Dispatch guide:** Start W0 (#8) first. W1 takes two tickets (#1 and #6); use seeded stars so the encounter can be tested before heat tuning lands. W2 and W3 share a crossing fixture; W1 and W5 share one dispatch ID; W3 publishes stable street-face and level IDs to W6. Reserve changes to the authored HK builders, `street_net.rs`, generator scripts or HUD with the coordinator before editing them. The snippets below are **illustrative Rust or test pseudocode**, not existing APIs unless identified as such. Numbers are proposed first trials, not measured specifications.

Run the baseline from the repository root:

```sh
cargo run --release -p GTCSA --bin GTCSA -- --gta --quality performance --stats
```

Record revision, preset, resolution, route/pose, simulation inputs and observed result. Keep raw traces, reference captures and test profiles outside shipping assets. For each ticket, submit one failing baseline example, the same example on the candidate, and one control that must remain unchanged.

## 2. Order of work

### Gate A — Reproduction and instrumentation

Before behavior changes:

- Capture the current release-mode startup, warm-up and steady-state frame times at the same fixed locations and camera poses. Include the hero area, at least two generated blocks, a traffic/tram corridor and a police approach.
- For each reported issue, record whether it reproduces on the current baseline. A visual observation is sufficient to open a fix task; root-cause claims require code-path or runtime evidence.
- Extend `--stats` through W0 to report rolling frame-time percentiles and hitch maxima rather than only a 120-frame average. Add CPU timings for fixed simulation, city/chunk work, traffic, bot spawning/reconciliation, vehicle updates, audio and render submission where practical. Keep GPU timing separate if supported by the renderer.
- Record counts alongside timings: active traffic, active vehicles, spawned/despawned bots, city chunks, visible/world/shadow draws, particle counts and any streaming/upload work. Avoid per-frame heap allocation in the profiler.
- Add a bounded hitch log (for example, frames over 50 ms) with stage timings and event counters. Do not print every frame during normal play.

**Gate A acceptance:** A QA run can identify whether a hitch is CPU-bound, GPU-bound, streaming-related or caused by a named simulation event. If the spike does not reproduce, keep instrumentation enabled for a longer representative soak and do not invent a cause.

### Gate B — Parallel implementation

After Gate A, W1–W6 can proceed in parallel using exclusive file ownership. W1 and W5 agree on a small police actor lifecycle contract before implementation; W0 owns its host-loop integration. W3 and W6 can share generated-world context, but must keep their source ownership separate and merge generated data only after both validate it.

### Gate C — Integration and verification

W0 integrates accepted module changes, then W7 runs the full release gate in Section 10. Any changed thresholds, gameplay numbers or generated-city density targets must be included in the final handoff with rationale and before/after evidence.

## 3. W1 — Slow wanted escalation and low-heat police interaction

### Kick-start #1: wanted pacing

1. Replay a miss into an inert wall from zero heat. Log the discharge, projectile count, witness status, crime type, heat delta and first dispatch time. Repeat with a burst, a multi-pellet discharge, a suppressed shot and a scripted lock shot. Determine which reports are intentional mission alarms and which represent only gunfire.
2. Build a table-driven fixed-time test before changing constants. As a first trial, give a witnessed discharge 2 points at most once per second of simulation time, never per pellet or per witness. With the current thresholds, sustained fire could reach one star at 4 seconds and two at 14 seconds; playtest both against the baseline. Preserve hearing as a separate system from reporting a crime.
3. Pass observation and simulation time into one rules entry point. If the game has no reliable witness signal for a location, document and test the fallback instead of silently treating all shots as witnessed. Don't bank reports during bribe suppression. Preserve explicit lock/robbery/ambush stakes via their own events rather than depending on ordinary gunfire to give a star.
4. Replay at two render rates with the same fixed-step inputs. Deliver the heat-versus-time table, updated HUD expectations and first-dispatch timestamps. Slower automatic fire escalation must not mean serious crimes stop working.

```rust
// Proposed rule tests: times in simulation seconds; each item is one discharge.
assert_eq!(stars_after_public_shots(&[0.0, 0.1, 0.2]), 0);
assert_eq!(stars_after_public_shots(&[0.0, 1.0, 2.0, 3.0, 4.0]), 1);
assert_eq!(heat_from_one_discharge(8 /* pellets */), heat_from_one_discharge(1));
```

### Kick-start #6: approach, talk, arrest

1. Start the release build with `--gta --gta-heat 1`, then repeat at 2 and 3 stars. Trace both dismounted crew and independently spawned infantry through `sync_gta_response` and the common bot attack path. Record the first movement, challenge, shot and heat-clear tick. Research question: can heat decay end the response before the player even hears the challenge?
2. Keep the **officer encounter** separate from the **vehicle phase**. Assign one lead officer per encounter ID. Approach over a reachable walk surface; show `POLICE: Stop here and lower your weapon` only when the lead is in sight and speaking range. Give the player a visible response window (trial: 4 seconds); don't start it while the officer is behind a wall or on the wrong deck.
3. Gate offensive actions for **all** low-heat responders, including reinforcements and fallback infantry. Flight alone initiates pursuit, not gunfire. A deliberate attack or higher-tier threat selects the existing hostile response. If heat legitimately clears before contact, stand down; never silently restart the timer or pin wanted heat indefinitely.
4. At arm's reach and on the same reachable level, resolve compliance once. Route `Arrested` through the host, not death handling. Replay compliance, flight, a blocked approach, interrupted contact, attack and two simultaneous officers. Verify the prompt clears, controls return, and wallet/stash are unchanged.

```rust
// Proposed host-level regression, not just a test of the state enum.
let log = play_encounter(one_star(), stationary_player(), two_officers());
assert!(log.before("challenge", "arrest"));
assert_eq!((log.shots_at_player(), log.arrests(), log.safe_respawns()), (0, 1, 1));
assert_eq!(play_encounter(one_star(), flees_only(), two_officers()).shots_at_player(), 0);
```

### Baseline facts and root-cause investigation

- `modes/gta.rs` currently defines `HeatCrime::Gunfire` as 12 heat, while the first star threshold is 10. `main.rs` reports every GTA shot via `gta.on_gunshot()`. Thus a single shot can currently cross the first threshold; this is a confirmed code-path explanation for fast wanted escalation.
- `police_response.rs` currently models `Rolling -> Stopped -> Dismounted -> Retired`; the arriving crew dismounts after a short delay. There is no investigate/challenge/arrest phase in that rules state machine.
- Inspect the host's police-bot profile setup and combat targeting before changing officer behavior. Confirm whether officers shoot immediately due to bot profile, target acquisition, or both.

### Implementation

- Keep star thresholds and high-severity crimes meaningful. Tune gunfire as a lower-impact, visibility/witness-aware crime rather than simply scaling every crime down. At minimum, multiple isolated shots should not cross a star threshold; sustained public gunfire should still accumulate heat at a deliberate pace.
- Keep explicit high-severity events such as officer injury/down, robbery alarm and mission-defined heat as distinct escalation sources. Do not let a quieter gunfire setting make these events inert.
- Add pure, deterministic tests for a few-shot sequence, sustained gunfire, suppressed/bribe-window behavior, decay and high-severity crime escalation. Tune values against expected play duration and document the final numbers.
- Add a low-heat police state path: dispatch/investigate, approach and stop at a non-threatening distance, issue an audible and/or HUD challenge, allow a brief response window, then attempt non-lethal arrest if the player remains nearby without aiming or firing.
- Define resistance transitions: shooting at officers, aiming at them at close range, fleeing the challenge radius, or escalation to a high wanted tier cancels the arrest attempt and transitions to pursuit/combat. Do not have every low-tier approach immediately deploy armed combat behavior.
- Implement a clear arrest outcome without a cash penalty in this patch: show an `ARRESTED` notice, clear wanted heat, withdraw the current response, and route the player through the existing GTA safe respawn flow. Keep arrest distinct from death in state/events and tests.
- Ensure police challenge/arrest is idempotent: a single unit cannot repeatedly arrest, reset or spawn duplicate officers; clearing heat or leaving the encounter cleans up its state.
- Preserve network snapshot compatibility. If a new police state is not replicated, keep it host-local and do not silently alter existing wire fields.

### Tests and acceptance

- `three_isolated_gunshots_do_not_raise_a_star` (or equivalent agreed tuning fixture).
- `sustained_public_gunfire_eventually_raises_heat`.
- `officer_down_and_robbery_alarm_escalate_as_designed`.
- `one_star_police_approach_challenge_and_arrest_without_damage`.
- `player_flight_or_attack_cancels_arrest_and_escalates_response`.
- `arrest_clears_wanted_and_uses_safe_respawn_once`.
- Manual capture/log evidence of one low-heat encounter and one resisted encounter.

## 4. W2 — Prevent taxi, traffic and tram intersections

### Kick-start #2: start with the parked tram

1. Inspect `map_hk_v021.rs::double_decker_tram`: Des Voeux has an authored **parked** tram near X/Z `(-74, -9.2)`. Overlay its solid footprint and the taxi's swept footprint on the actual lane path. Record actor ID and transform owner for each. A static tram needs a persistent occupied area, not a simulated timetable. Only add moving-tram reservations if a separate moving actor is identified.
2. Reproduce with one taxi approaching the occupied corridor and another entering via a successor lane. `AmbientTrafficPool::update` currently searches `kept` for leaders: reverse actor iteration in the fixture to expose an order-dependent result. Read the existing spatial index and IDM code before adding another collision scan.
3. Snapshot occupancy once per fixed tick. Propose movements, resolve overlapping swept envelopes in stable order, then commit positions. Check spawn and lane transitions too. Stop before a blocked zone, reroute where a legal alternative exists, and release temporary reservations only after the rear clears. Compare world-space height intervals, not just lane IDs: a taxi on a flyover must not block the tram below.
4. Run a fixed-seed queue through red/green cycles, a merge and a stacked crossing. Count penetration, longest wait after a crossing becomes free, and candidate checks per tick. Deliver one overlay before/after; confirm a cleared queue moves again without reducing the traffic pool.

```rust
// Candidate conflicts only; rank grants deterministically after this check.
let conflicts = swept_xz.intersects(other.swept_xz)
    && bottom_y < other.top_y && other.bottom_y < top_y
    && enter_tick < other.leave_tick && other.enter_tick < leave_tick;
// A parked hull occupies its height interval for the full test horizon.
```

### Root-cause investigation

- `metamap/traffic_ai.rs` keeps ambient traffic as lane-and-distance actors, excludes lanes marked `is_tram_track` from ambient car spawns, and enforces `AMBIENT_MIN_SPACING_M` only between vehicles on the same lane.
- Verify whether trams are active moving actors, externally authored/moving visuals, or only lane/stop metadata in the reproducer. The static lane metadata alone does not provide a tram collider or time-dependent occupancy.
- Check whether the reported collision is between two registry/physics vehicles, between ambient traffic and a tram visual, or between a car and the tram rails. Avoid adding redundant collision systems before identifying the two transform authorities.

### Implementation

- Establish one shared traffic occupancy/reservation interface for moving cars and trams. A vehicle crossing a tram lane must reserve the swept crossing interval with a time margin; a tram must have right of way and cars must yield/stop before the rail envelope.
- Use vehicle length/width and current speed to compute safe gaps and braking distance; fixed center-point spacing is not enough at intersections or lane merges.
- Keep same-lane IDM following, but make leader selection independent of vector insertion order and include adjacent/merging lane conflict checks where trajectories converge.
- Ensure physical drivable vehicles and AI/ambient representations cannot occupy the same lane slot as separate simulated bodies. If an ambient vehicle is promoted to a physical registry vehicle, transfer ownership atomically and remove its old kinematic actor.
- Add low-speed contact resolution or collision avoidance for residual overlap, with a bounded recovery behavior rather than allowing visual interpenetration.
- Keep traffic deterministic for a fixed seed and update interval. Do not solve collisions by globally disabling tram tracks or removing taxis.

### Tests and acceptance

- Unit fixtures for same-lane following, lane merge, perpendicular crossing and car yielding to tram; include an overpass control where neither actor yields.
- Property test or deterministic simulation of a busy intersection: no two vehicle swept envelopes overlap beyond the documented tolerance.
- Regression test that ambient pool size, recycling and same-seed determinism remain intact.
- Manual 5-minute traffic/tram pass through the hero corridor at normal and performance quality, with no visible clipping or persistent deadlock.

## 5. W3 — Make the generated city coherent and developed

### Kick-start #3: study two routes, then build one block

1. **Survey the shipped city first.** Start at `SEAM_CHUNK` (`-2,-1`) and compare `TRIAL_CHUNK` (`-3,-2`) in `district_plan.rs`. Photograph the same walking-height view of each and mark the longest unintended blank frontage, nearest usable entrance, skyline landmark and any road that exists on the minimap but is unreadable on foot. Record buildable frontage metres, not just buildings per chunk.
2. **Study Night City as a playable place.** Start with the [Domus interview with the environment team](https://www.domusweb.it/en/architecture/gallery/2020/12/21/night-city-how-the-cyberpunk-2077s-megalopolis-was-built.html). Trace one legal playthrough or publicly viewable continuous walk from a Japantown alley up to a balcony or plaza. Compare with the [Kabuki Roundabout market route](https://aftermath.site/cyberpunk-urban-design/). Mark where a landmark disappears and reappears, where a narrow approach opens, which overhead routes actually connect, and which are scenery. Record the URL, timestamps or in-game poses and three annotated observations. Do not infer connectivity from a skyline still.
3. **Study Chongqing in section.** Use [Kuixing Tower and Linjiang Road](https://www.ichongqing.info/2026/10/31/a-more-livable-visitor-friendly-chongqing-new-planning-rules-start-in-january/) for an upper plaza that functions as street level, and [Hongyadong](https://www.ichongqing.info/attraction/hongyadong/) for the relationship between a hillside frontage and the riverside below. Find two views of the *same* site at different levels. Draw the uphill approach, downhill road, entrance thresholds, pedestrian connection and retaining structure. Label unknown heights or inaccessible paths as unknown. Treat these as independent references, not a claim about CDPR's inspirations.
4. **Translate, don't trace.** Deliver a plan view, a longitudinal street profile and one cross-section for an original Hong Kong market block. Give each level a job: lower tram/service road, middle shop arcade connected to the hillside, upper pedestrian link into a real podium entrance. Show exactly where the taxi drives and how someone walks from the stop to the upper entrance and back by a different path. Compare two alignments; reject any that needs a teleport, seals a mission door, or rests a bridge pier in a lane. Keep third-party imagery out of the game bundle.
5. **Greybox the route before dressing it.** Start with `GradeKey`, `BridgeSpec` and `StreetLayer` from `street_net.rs`; reuse the existing street and bridge surface queries. Connect lower and upper walk nodes only through explicit stair/ramp/landing edges. An X/Z overlap is not a junction. For a drivable upper road, give it its own road alignment, approaches and lane IDs; a pedestrian bridge mesh is not a road. Request a schema extension only if two existing layers cannot express the slice without ambiguity.
6. **Accept the slice, then scale the rule.** Drive below while a pedestrian traverses above; walk the entire loop with the minimap on; repeat near an LOD boundary. Check controller grounding, tram/vehicle headroom, underside collision, ramp grades with the actual vehicle, door access, sign/mission marker levels and landmark sightlines. Compare frontage coverage and W0 frame tails at the same poses. Only then extend the block rule to other eligible chunks: use a continuous market edge in one district and stepped residential terraces in another, while preserving named open spaces. Rebuild fixtures twice and compare digests.

```rust
// Existing field names; illustrative metres, NOT surveyed Chongqing dimensions.
let grade = [
    GradeKey { station_m: 0.0, height_m: 0.0 },
    GradeKey { station_m: 80.0, height_m: 4.0 }, // 5% road grade
];
// BridgeSpec.clearance_m measures to deck TOP, not clear space below.
let underside_y = grade_at(deck.station_m) + deck.clearance_m - deck.thickness_m;
assert!(underside_y - highest_road_y_under_span >= tallest_served_vehicle_m + margin_m);
assert!(walk_graph.reachable(lower_stop, upper_door));
assert!(!lane_graph.has_turn_at_xz_only(lower_road, upper_road));
```

**World handoff:** Side-by-side source observation / original design decision / in-game proof. Include a matched pair of photos from above and below the *same crossing*, one continuous walk, one taxi traversal, and the cost in visible draws and p99 frame time. A denser aerial map with the same blank walk at street level does not pass.

### Art direction

Use Cyberpunk 2077's Night City as a high-level reference for **urban composition**, not as a source to copy: strong district silhouettes, dense but legible street canyons, visible landmarks, vertical circulation, layered roads/transit, signage and lighting that vary by district, and purposeful negative space. Keep the project's Hong Kong identity and use original geometry, signage and layouts. The existing [Cyber Hong Kong art guide](cyber-hong-kong-art-overhaul.md) remains the local visual direction.

### Investigation and implementation

- Inventory the generated area by chunk: buildable land, road/water/infrastructure exclusions, building-lot count and footprint ratio, landmark visibility, traversable links and distance from the hero boundary. Separate deliberately open land from accidental underdevelopment.
- Walk and capture a fixed route from hero blocks through the boundary into at least two generated districts. Include pedestrian-height views, not just a top-down density map.
- Use `district_plan.rs` and canonical lot/layout inputs as the source of truth. Extend occupied blocks with contiguous frontage and usable block structure, not isolated random buildings. Preserve route/mission/vehicle clearance and the shared hero/generated boundary.
- Establish a small number of skyline landmarks and district-specific massing rules: dense mixed-use low/mid-rise blocks at street level, taller landmark clusters in selected districts, varied rooflines, alleys/plazas and layered transit/overpasses where the layout supports them.
- Increase frontage continuity and lot occupancy only on eligible land. Leave explicit waterfront, parks, rail, road and civic space open. Do not meet a density target by placing filler boxes, bollards or inaccessible geometry.
- Produce a one-page reference board or annotated captures tying each art-direction goal to one in-game location, plus before/after walk-through evidence.
- Keep gameplay anchors, collision, ground queries, nav/traffic graph, minimap and streamed chunk bounds consistent with the changed layout.

### Tests and acceptance

- City compiler/check mode passes and two clean builds produce identical generated outputs.
- Density report includes eligible area/count and excluded-area reasons per sampled chunk.
- No road, rail, bridge, mission destination or walkable route becomes blocked; no building collider overlaps a traffic or tram envelope.
- Hero-to-generated route has continuous visual and spatial transitions, and two distinct generated districts are recognizable without relying only on signage/color grading.
- QA walk-through/captures cover hero edge, a near generated block and a non-adjacent generated district.

## 6. W4 — Remove ringing from ordinary surface impacts

### Kick-start #4: identify the sound the player hears

1. Record metal, concrete and empty-air shots at equal volume, first at zero heat and then just below a star threshold. Tag every sound with tick, cause and sound ID. Compare `ballistics.rs` impact selection, per-shot casing playback and **both** `HeatEscalated` handling paths in `main.rs`; a 2D `Tinnitus` cue on a star change can sound like the wall ringing.
2. Listen to each suspect in isolation, then in the full mix. Fix the confirmed cause: replace a tonal material hit with a dry transient (or silence); remove tinnitus as an ordinary wanted notification via W0 if that is the source. Do not globally silence `Tinnitus`, `BulletWhiz` or legitimate glass breaks.
3. Add event-selection tests independent of the audio device, and deliver level-matched before/after recordings with the flashbang or helmet effect as a positive control.

```rust
for surface in [Metal, Concrete] {
    let ids = record_audio(ordinary_hit(surface).crossing_wanted_threshold());
    assert!(!ids.contains(&SoundId::Tinnitus));
    assert!(!ids.contains(&SoundId::FlashRing));
}
assert!(record_audio(local_flash_exposure()).contains(&SoundId::FlashRing));
```

### Root-cause investigation

- Trace the actual sound event from a reproducible surface hit. `ballistics.rs` maps some metal mesh breaks and ricochets to `SoundId::BulletWhiz`; this high-frequency projectile sound is a likely source of the perceived ringing.
- Keep separate the explicit tinnitus effects used for helmet/flashbang feedback and some wanted-level/mission events. The reported issue is ringing caused by hitting surfaces, not a request to remove all tinnitus effects.
- Check vehicle prop impact mapping separately: `main.rs` currently maps `MetalCrunch` to `CasingBounce`. W0 owns that host call-site adjustment if evidence shows it contributes.

### Implementation

- Ordinary non-destructive hits on metal/concrete should use a short, non-tonal impact or no sound, not `BulletWhiz`/`Tinnitus`.
- Keep `BulletWhiz` for actual projectile pass/ricochet events only when its audible result is not perceived as a sustained ring; otherwise replace with a dedicated brief ricochet sound.
- Preserve glass/wood break cues, weapon report, casing and intentional flashbang/helmet tinnitus.
- Add an audio event mapping helper or pure selection tests so material-to-impact sound does not regress into a ringing ID.

### Tests and acceptance

- Tests cover ordinary metal surface impact, metal ricochet, glass break, wood break and vehicle metal crunch mappings.
- Manual A/B audio check using representative metal, concrete, wood and glass hits. Ordinary surface strikes produce no sustained high-pitched ringing; unrelated tinnitus scenarios remain unchanged.

## 7. W5 — Stop police vehicles disappearing near the player

### Kick-start #5: trace the car, not just its mesh

1. Walk toward the same patrol car with heat held steady by the test harness, then with natural decay, then during a tier replacement. Log `unit_id`, `vehicle_id`, phase, occupant, distance, draw submission, body count and withdrawal reason. Include crossing the 30 m police LOD boundary.
2. Set a trace at `sync_gta_police_vehicles -> withdraw_police_vehicle`. The host already excludes the currently driven vehicle, but a change of desired kind can retire a car the player has *not yet* entered. If the body survives and only the mesh disappears, investigate near-LOD bounds/assets instead.
3. Separate ending a dispatch from collecting its physical hull. A nearby retired car can remain parked and enterable without continuing to spawn crew. Bound abandoned hulls; defer new dispatch under a full budget rather than evicting a protected vehicle in view. Make cleanup idempotent and return its slot exactly once.
4. Verify approaching, entering, driving away and exiting across a tier change; then leave the area and confirm eventual cleanup. Hand W1 an encounter-ended event, not an instruction to delete the car immediately.

```rust
// Proposed collection predicate; keep distances/grace periods in one policy.
let collectible = dispatch_finished && !occupied && !interaction_pending
    && distance_m > retire_radius_m && unseen_secs >= grace_secs;
assert!(!collectible || !registry.is_player_driven(vehicle_id));
```

### Root-cause investigation

- Reproduce by approaching a police vehicle from a distance at walking speed; record its stable unit ID, actor/registry state, position, draw/LOD state and physics body count on each side of the disappearance.
- Classify the failure as logical retirement/despawn, registry activation/deactivation, actor/body duplication, asset/LOD visibility, or camera/frustum culling. Do not treat a visual LOD transition as a lifecycle bug without checking the body and stable ID.
- Inspect the interactions among `sync_gta_police_vehicles`, `withdraw_police_vehicle`, the registry lifecycle and the rule `Rolling/Stopped/Dismounted/Retired` phase transitions.

### Implementation

- Make police vehicle identity stable from dispatch through approach, stop, dismount, player interaction and final withdrawal. Distance-based streaming must not create a second hull or delete a live/approaching response.
- Never retire a vehicle solely because the player is near it. Deactivate only when its rules state is retired or it is outside a deliberate far-streaming policy; retain logical state across any visual/physics deactivation.
- Make registry activation idempotent and protect player-driven or police-controlled vehicles from generic cleanup. Update transforms through exactly one authoritative actor.
- If evidence indicates LOD/culling rather than despawn, correct bounds/visibility for the police vehicle asset and add a close-range capture regression. Keep LOD changes smooth and do not force all vehicles to highest detail citywide.

### Tests and acceptance

- Deterministic lifecycle test approaches the spawned police unit from outside the active radius to interaction distance; stable ID remains live and body count remains one.
- Test repeated streaming/activation calls do not duplicate or retire a responding unit.
- Test that an actually retired unit is cleaned up once and a player-driven police vehicle is not removed.
- Manual approach from front, side and rear with no pop-out, disappearance or reappearance.

## 8. W6 — Deduplicate generated storefront signs

### Kick-start #7: distinguish a double draw from a repeated tenant

1. Pick one bad hero storefront and one generated storefront. Inspect `map_hk_cyberpunk.rs` (authored tong lau signboard), `archetypes.rs::paint_high` and the `frontage.rs` sockets. Temporarily colour candidates by emitter; confirm the emitter is on the live render path. A bracket or bilingual board is not itself a duplicate.
2. Inventory by `(street face, level, tenant, socket)` and separately by **artwork identity**. Coincident boards with different emitters need one owner; different neighboring shops with identical art need an assignment rule. Do assignment on a complete street-face plan in stable order, including neighbors across chunk boundaries, before clipping to chunks or baking LODs.
3. Pick from the district's approved atlas variants, rejecting adjacent duplicate artwork. With no valid candidate, omit optional secondary boards rather than rerolling indefinitely. Keep required venue/wayfinding labels and test them explicitly.
4. Compare full/baked/far draws, reversed chunk load order and a reload from the same seed. Deliver a storefront strip annotated with shop IDs and atlas IDs, not just an isolated sign screenshot.

```rust
// Proposed build-time assignment; shared by every visual LOD.
if claimed_sockets.insert(socket_key) {
    let chosen = ranked_variants(seed, tenant_id)
        .find(|v| !adjacent_art_ids.contains(&v.art_id));
    emit_optional_board(socket_key, chosen);
}
```

### Root-cause investigation

- Compare storefronts showing duplicates against the corresponding lot/frontage ID and render LOD. Determine whether the repeated sign is emitted twice by overlapping sources (archetype geometry plus frontage kit), by two adjacent bays using the same tenant identity, or by duplicate frontage plans/batches.
- Inspect both `frontage.rs` sign brackets/bays and sign-like geometry in `archetypes.rs`; check full, baked and HLOD paths for the same sign being retained twice.
- Capture the lot ID, face, bay index, sign socket and emitted mesh batch when the duplicate is found.

### Implementation

- Give one system ownership of each sign element. If the frontage kit is active for a face, suppress the archetype's redundant sign geometry for that same face; do not suppress unrelated architectural fins or signs on other elevations.
- Ensure one frontage plan is generated per stable lot-face ID and one tenant/sign identity per bay. Use stable seeded variation with neighbor-aware selection so adjacent bays do not repeat the same sign artwork by accident.
- Preserve intended multiple signs on different floors/faces when they are visibly separate and architecturally justified.
- Keep all LODs consistent: signs should not double at a transition or flicker due to slightly offset duplicate meshes.

### Tests and acceptance

- Deterministic mesh/socket test asserts unique sign owner IDs and no coincident duplicate sign transforms for a frontage.
- Test both hero and procedural storefronts, including lot corners and each supported LOD.
- Art review capture of several adjacent storefront bays: no touching/overlaid duplicate signboards; intentional multi-level signage remains possible.

## 9. W0 — Diagnose and eliminate intermittent frame drops

### Kick-start #8: capture the frame that took 200 ms

1. Use a fresh test profile. Run a stationary control, then repeat a recorded route: cross the hero boundary, turn toward dense frontage, drive through traffic, trigger police dispatch, wait for a street event. Include a soak of at least 10 minutes to cover the nominal 480-second event interval, not just a brief FPS sample. Record startup separately.
2. Instrument frame boundaries **before** changing spawn behavior. Store a fixed-capacity sample per render frame, not per simulation tick. Attribute all fixed steps to the frame; record acquire/present waits, frame-cap sleep, candidate scans, cohort creation, residency upload bytes, radio track changes and the 5-second `flush_gta_profile` path. A wait on presentation is not proof of GPU bottleneck; use a Metal System Trace or supported GPU timestamps for ambiguous frames.
3. From the three worst frames, pick one hypothesis and one falsifying experiment: e.g. same blocked lanes with cached candidates versus unchanged traffic, or same save schedule with a clean versus dirty test profile. Compare timings and work counts and ensure gameplay events still occur. Do not ship a diagnostic switch that hides the workload as the fix.
4. Replay baseline and candidate three times with equal resolution, present mode, seed, route and event schedule. Deliver per-run p50/p95/p99/max, counts over 50/100/200 ms, worst-frame trace and instrumented versus uninstrumented overhead. Report unknowns; a lower average is not proof the hitch is gone.

```rust
// Proposed telemetry: bounded storage, no per-frame formatting or disk writes.
let slot = frame_index % history.len();
history[slot] = FrameSample { frame_ms, sim_steps, sim_ms, present_wait_ms,
    spawn_attempts, spawned_bots, upload_bytes, save_ms };
if frame_ms >= 100.0 { hitches.push_overwriting_oldest(history[slot]); }
// Flush summaries outside the measured window; align events by frame/tick ID.
```

### Instrumentation requirements

- Preserve existing average FPS/draw counts, and add rolling p50/p95/p99/max frame time plus a small recent hitch ring buffer. Report only on `--stats` or an explicit diagnostics flag.
- Time CPU stages around fixed simulation and rendering, with special counters for traffic pool update/spawn attempts, police/gang reconciliation, bot creation/destruction, city/chunk streaming, physics, audio queue, texture upload and draw submission.
- Add counters for candidate lanes scanned, spawn attempts/rejections, spawned/recycled traffic, bot requests and actual bots spawned, vehicle activations, particle creation and chunk residency transitions.
- Keep the profiler bounded and cheap: no per-frame formatted strings or unbounded trace logs.

### Investigation and fixes

- Reproduce with the exact route/seed under `--release --gta --quality performance --stats`, then compare a stationary control and a moving/turning route. Run cold-start and warmed-up trials separately.
- Correlate each hitch with counters and stage timings. A spike near traffic refill or bot reconciliation is a hypothesis until the timing confirms it.
- Check `AmbientTrafficPool::try_spawn`: the current refill loop may retry up to `capacity * 16` times and rescan lanes while the pool has open slots. Measure this path under sparse/blocked candidate lanes; if it is a hotspot, cache/filter candidates or bound attempts by elapsed/work budget while preserving deterministic traffic.
- Check city streaming/texture uploads, per-step bot spawning, vehicle activation and any repeated world compilation/large allocation. Fix the measured source, not just the most visible counter.
- If a large task must be deferred to a later frame, make it incremental and deterministic, with a clear completion budget. Do not introduce visible delayed spawns or broken gameplay to hide a frame spike.
- Retain instrumentation or a concise opt-in diagnostic path in the release branch for follow-up; do not leave verbose profiling enabled by default.

### Tests and acceptance

- Unit or stress tests cover bounded traffic refill work in sparse/no-valid-lane cases and bounded spawn/reconciliation bursts.
- Capture a warmed-up 5-minute release-mode run across hero, generated-city and traffic areas. Report device/OS/GPU, preset, average/p95/p99/max frame time and hitch causes.
- No unexplained 5–10 FPS excursion or repeated >100 ms frame remains in the acceptance run. If a hardware-specific event remains, identify it, provide a reproducible trace and have Release QA explicitly accept or block release; do not label it fixed.

## 10. Final release gate

Run from a clean worktree after all swarm branches are integrated:

1. `cargo fmt --all -- --check`
2. `cargo test --workspace`
3. `cargo check --workspace --all-targets`
4. `cargo build --release -p GTCSA --bin GTCSA`
5. Existing city/map validators and deterministic generation checks for any changed inputs.
6. GTA smoke run with `--gta --quality performance --stats`; exercise wanted escalation, low-heat police arrest, resisted police response, taxi/tram traffic, police vehicle approach/entry, storefront route and the performance soak.
7. Regression run in at least one non-GTA mode to verify that wanted/police/audio/traffic changes did not leak into unrelated modes.
8. Attach test output, before/after captures, traffic/police reproduction notes and the performance report to the swarm handoff. No unresolved severity-one crash, missing vehicle, city route break or unexplained frame hitch may be marked complete.

The coordinator owns merge order and conflict resolution. Each agent's final handoff must list changed files, tests run, known limitations and any requested integration hook. Release QA signs off only after the complete integrated build passes this gate.
