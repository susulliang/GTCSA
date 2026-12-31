# D2 Central — reference protocol log (kickoff and handoff)

- Branch: `v026/w3-d2-central`, cut from `5d4e42f47e202809594ef758c18589cfd44e5682`
- Authoritative layout: `roadmaps/v0.2.6-city-framework-b.svg` (Option B only; Option A is not built)
- Write set: `assets/maps/hk_downtown/plan_v0217/districts/central/**` and `captures/v026/central/**`
- Images are read-only and are not copied, traced or redistributed. `target_look/city_plan.png` is mood only.

## Kickoff — 2026-12-17

### `target.tiff` (D2 assigned image)

| field | record |
|---|---|
| filename | `target.tiff` (repo root) |
| sha256 | `6b4477a214466d3e264fa982464fd6be0f2bd2a856dacfb535701a69ab1a3bd6` |
| provenance | blocked third-party; not an authoritative plan |
| visible fact | A red `24時間営業` blade and a blue `HOテル` blade face each other across a narrow wet street; a white `MOTEL` marker sits on the far axis above a steam vent; the right-hand glazing curves away from the street. |
| inference | The street reads as one axis because a single distant vertical marker terminates it, not because the facades are symmetric. Wetness is local to the asphalt and the steam vent; the service return stays matte. |
| resulting design / test | Cut one 10 m commercial street at `x=-55` from the hero edge to the R3 forecourt with the `MOTEL` marker on axis; keep a separate 6 m matte service lane at `x=-99` with two loading doors, six vents and three lamps. Capture both street ends. Keep the current mission, arrest and vehicle-entry tests unchanged. |
| matching in-engine pose | `D2-AX-NIGHT`: `--cam-pos -55.0,1.65,132.0 --cam-yaw 0.0 --cam-pitch 0.02 --tod 21.5 --weather rain --exposure-lock 0.8` (GPU skipped on this host) |
| reverse pose | `D2-REVERSE`: `--cam-pos -55.0,1.65,183.0 --cam-yaw 3.1416 --cam-pitch 0.02` |

### `target_look/city_plan.png` (mood reference only)

| field | record |
|---|---|
| filename | `target_look/city_plan.png` |
| sha256 | `f95c4e7e9c250d3090df66a874acf955461b0f19cf981312a4da9a34b02c9b57` |
| provenance | blocked third-party; not an authoritative plan |
| visible fact | A dark blue-grey city map with a yellow route hierarchy, small red service icons and large third-party district labels; it does not draw these five districts. |
| inference | The image teaches route hierarchy and night palette, not block boundaries. One emphasized axis should carry the eye while service lanes recede into dark walls and small pools of light. |
| resulting design / test | Mood only: one lit commercial axis, one dim service lane, no global neon wash and no mirror reflection on every surface. No boundary, coordinate, port or grade is taken from this image. |
| matching in-engine pose | `D2-SERVICE-REVERSE`: `--cam-pos -99.0,1.65,170.0 --cam-yaw 3.1416 --cam-pitch 0.0 --tod 21.5 --weather rain` (GPU skipped on this host) |

## Handoff — re-opened 2026-12-17

Both files were re-opened immediately before handoff. No visible fact, inference, design or pose changed.
The final state is the signed port copy, the eight chunk rows, the per-parcel recipe table and the
ten detail clusters in `district.json` plus the evidence under `captures/v026/central/`.

| file | sha256 | re-check |
|---|---|---|
| `target.tiff` | `6b4477a214466d3e264fa982464fd6be0f2bd2a856dacfb535701a69ab1a3bd6` | unchanged; axis and local-wetness rule still match the detailed street |
| `target_look/city_plan.png` | `f95c4e7e9c250d3090df66a874acf955461b0f19cf981312a4da9a34b02c9b57` | unchanged; still mood only, no boundary traced |

## Environment

No `/dev/dri`, no `vulkaninfo`, no Vulkan ICD and no audio device. Every engine-rendered capture is
`environment_skipped_no_gpu` and is never reported as passed. The CPU vector sheets in this directory
are design evidence, not rendered frames.
