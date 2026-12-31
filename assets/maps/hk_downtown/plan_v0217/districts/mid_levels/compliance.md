# D5 Mid-Levels — v0.2.7 Wave 2 chunk compliance

Branch `v027/w2-d5-mid-levels`, base `v027/w1-integration-2` = `f3c4ca4`. Generated from `compliance.json`; every value is recomputed by `verify.py`.

| # | chunk | disposition | parcel | recipe | frontage | m | build-to m | status | support | door level | same-level walk | party walls | wrong-level | served |
|---:|---|---|---|---|---|---:|---:|---|---|---|---|---:|---:|---|
| 1 | `hk026:chunk:-3,2` | reworked | `ml_two_level_west` | `stepped_terrace` | south edge | 36.0 | 22.26 | set_back | terrace 6.0 | terrace 6.0 / ground 0.1 | `threshold:1` (threshold) | 0 | 0 | no |
| 2 | `hk026:chunk:-3,3` | reworked | `ml_terrace_perforated_west` | `perforated_megablock` | south edge | 64.0 | 2.00 | on_build_to | terrace 6.0 | terrace 6.0 / ground 0.1 | `public_open_space:2` (public_open_space) | 0 | 0 | yes |
| 3 | `hk026:chunk:-2,2` | reworked | `ml_service_megablock` | `perforated_megablock` | north edge | 36.0 | 0.00 | on_build_to | terrace 6.0 | terrace 6.0 / ground 0.1 | `public_open_space:1` (public_open_space) | 0 | 0 | yes |
| 4 | `hk026:chunk:-2,3` | reworked | `ml_terrace_step_west` | `stepped_terrace` | south edge | 48.0 | 0.00 | on_build_to | terrace 6.0 | terrace 6.0 / ground 0.1 | `public_open_space:1` (public_open_space) | 0 | 0 | yes |
| 5 | `hk026:chunk:-1,2` | open space | — | terrace_park | reserve 6656 m² | — | — | — | 6.0 | — | — | 0 | 0 | control |
| 6 | `hk026:chunk:-1,3` | open space | — | terrace_park | reserve 0 m² | — | — | — | 6.0 | — | — | 0 | 0 | control |
| 7 | `hk026:chunk:0,2` | open space | — | terrace_park | reserve 6656 m² | — | — | — | 6.0 | — | — | 0 | 0 | control |
| 8 | `hk026:chunk:0,3` | open space | — | terrace_park | reserve 0 m² | — | — | — | 6.0 | — | — | 0 | 0 | control |
| 9 | `hk026:chunk:1,2` | reworked | `ml_two_level_podium` | `recessed_service_base` | south edge | 80.0 | 8.90 | set_back | terrace 6.0 | terrace 6.0 / ground 0.1 | `seam:1` (sidewalk) | 0 | 0 | yes |
| 10 | `hk026:chunk:1,3` | reworked | `ml_terrace_block_west` | `stepped_terrace` | east edge | 68.0 | 0.00 | on_build_to | terrace 6.0 | terrace 6.0 / ground 0.1 | `sidewalk:1` (sidewalk) | 0 | 0 | yes |
| 11 | `hk026:chunk:2,2` | reworked | `ml_crown_podium` | `crescent_podium` | south edge | 76.0 | 8.32 | set_back | terrace 6.0 | terrace 6.0 / ground 0.1 | `threshold:1` (threshold) | 0 | 0 | yes |
| 12 | `hk026:chunk:2,3` | reworked | `ml_terrace_block_east` | `stepped_terrace` | east edge | 72.0 | 0.00 | on_build_to | terrace 6.0 | terrace 6.0 / ground 0.1 | `sidewalk:1` (sidewalk) | 0 | 0 | yes |
| 13 | `hk026:chunk:3,3` | reworked | `ml_crown_east` | `crescent_podium` | east edge | 76.0 | 0.00 | on_build_to | terrace 6.0 | terrace 6.0 / ground 0.1 | `public_open_space:1` (public_open_space) | 0 | 0 | yes |
| 14 | `hk026:chunk:4,3` | reworked | `ml_service_base_mid` | `recessed_service_base` | west edge | 48.0 | 14.00 | set_back | terrace 6.0 | terrace 6.0 / ground 0.1 | `public_open_space:1` (public_open_space) | 0 | 0 | no |
| 15 | `hk026:chunk:5,3` | reworked | `ml_service_base_east` | `recessed_service_base` | west edge | 36.0 | 4.37 | on_build_to | terrace 6.0 | terrace 6.0 / ground 0.1 | `sidewalk:2` (sidewalk) | 0 | 0 | yes |
| 16 | `hk026:chunk:6,3` | reworked | `ml_terrace_arm` | `stepped_terrace` | east edge | 60.0 | 10.00 | set_back | terrace 6.0 | terrace 6.0 / ground 0.1 | `public_open_space:1` (public_open_space) | 0 | 0 | yes |

Walk kinds in the table: `threshold` / `sidewalk` / `public_open_space`. A frontage whose serving walk is a named public open space is a designed public edge, not a blank one.

The frozen W0 walk crosses the parcel polygon in plan on three chunks: `ml_terrace_step_west` 20 m², `ml_terrace_block_west` 792 m², `ml_terrace_block_east` 960 m². That is a W0/A1 conflict (inset the building or clip the walk), not a district-data claim.

## Metrics

| metric | before | after | method |
|---|---:|---:|---|
| served frontage | 20.49% | 88.00% | before: fixture chunk frontage; after: parcel frontage with a door <= 12 m from a same-level owned walk |
| longest blank run | 128.0 m | 48.0 m | before: fixture chunk edge; after: longest unserved parcel frontage edge |
| fallback ground cells | 12309 (100.00%) | 0 (0.00%) | 1 m cells on the declared lower network with no surface at 0.1 m |
| door wrong-level samples | 24 | 0 | a door whose level, walk level or support disagree |
| route wrong-level samples | 219 | 0 | 2 m samples on a leg that changes level without stair or ramp |
| W1 walk wrong-level samples | 95 | 95 | tool-owned metric; unrelated to district data (see blockers) |
| distinct silhouettes | 4 | 8 | base archetypes kept outside the parcels + district silhouettes |

## Leg B

`hk026:proposed_structure:d5_leg_b_retaining_wall` stays reserved: 128.0 m at x=384, step 5.9 m, openings 0, ports 0, `port_possible=false`, status `proposed`. `verify.py` recomputes the 128 m length, the 5.9 m step and that no frozen edge crosses x=384 on z[256,384).

## Blockers for the generator

- **A1 / walk_parcel_overlap** — The frozen W0 sidewalk/public open space crosses three parcel polygons in plan: ml_terrace_block_west 792 m2, ml_terrace_block_east 960 m2, ml_terrace_step_west 20 m2. Either the parcel is a lot with an inset building or the walk must be clipped; otherwise the building footprint erases an owned sidewalk.
- **B1 / sidewalk_socket** — Six of the twelve public doors open onto a named public open space at 6.0 m, not onto a sidewalk or threshold: ml_service_megablock, ml_terrace_perforated_west, ml_terrace_step_west, ml_crown_east, ml_service_base_mid, ml_terrace_arm. If the generator requires a curb socket, B1 must add a sidewalk along those park/reserve edges; the district data names the walk either way.
- **W0/A1 / surface_contract** — The frozen surfaces contract has 166 D5 surfaces, all at terrace 6.0 m and zero at ground 0.1 m. The lower level (three service lanes, three ramps, twelve docks) is district-proposed only; W0 must adopt the 18 ground surfaces or the generator will drop the lower level.
- **W0/A1 / stacked_levels** — The 0.1 m service lanes share XZ with 6.0 m carriageway/sidewalk surfaces (5.9 m separation >= 2.5 m minimum). The XZ-only occupancy check must not suppress either level.
- **W0/A1 / door_contract** — Twelve frozen W0 doors sit 1.4-25.8 m from their parcel wall (they were placed on the sidewalk edge). The district now publishes the wall socket and the approach length; W0 should either move the door to the wall or record the approach as a plot threshold.
- **B / enclosure** — Two parcels stay set back more than the 12 m served radius: ml_two_level_west 22.26 m and ml_service_base_mid 14.0 m. They are the remaining 36 m and 48 m blank runs.
- **C1 / walk_metric** — The W1 walk metric still reports 95 wrong-level samples because it joins terrace stations to the nearest ground lane. D5 has no released 6.0 m lane; C1 must either release R4/R5 at terrace level or the metric needs a level-aware join. District data cannot change this count.
- **B / party_walls** — No two D5 parcels share a boundary (nearest gap > 6 m), so no party wall exists. A continuous shophouse wall needs B1 to re-cut the blocks; district data alone cannot create one.

