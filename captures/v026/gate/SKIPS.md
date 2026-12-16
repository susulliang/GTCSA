# Wave 3 environment-skipped items

Host: Debian 13, 5 vCPU, 9 GB, no `/dev/dri`, no `/usr/share/vulkan/icd.d`, no `vulkaninfo`, no `/dev/snd`.
These items were **not run**. They are not passes. Commands assume the release binary is built with
`cargo build --locked --release -p GTCSA --bin GTCSA` and a Vulkan ICD is installed (for example
`mesa-vulkan-drivers` / lavapipe for CI, or a hardware driver on a GPU host).

## Packages and render tests

| item | reason | command a GPU host uses |
|---|---|---|
| packaged run | no Vulkan ICD | `tools/gate_package.sh --require-gpu` |
| fresh-checkout packaged run | no Vulkan ICD | `tools/gate_package.sh --fresh-checkout --require-gpu` |
| `w3_proto_lavapipe_captures` (city_chunks and workspace runs) | no software adapter | `cargo test -p GTCSA --bin GTCSA city_chunks::` on lavapipe |
| `street_env_card_tints_wet_reflections` | no software adapter | `cargo test --workspace` on lavapipe |
| `debug_views_expose_roughness_cover_and_emission` | no software adapter | `cargo test --workspace` on lavapipe |
| `wet_pooling_follows_basin_and_cover` | no software adapter | `cargo test --workspace` on lavapipe |
| `masked_emission_keeps_the_sign_housing_dark` | no software adapter | `cargo test --workspace` on lavapipe |
| `flat_path_has_no_shadow_or_gi_bindings` | no software adapter | `cargo test -p engine_render` on lavapipe |
| `flat_scene_lavapipe_capture` | no software adapter | `cargo test -p engine_render` on lavapipe |
| `flat_pipeline_creates_on_software_adapter` | no software adapter | `cargo test -p engine_render` on lavapipe |
| ten-minute matched cost run | no hardware GPU; software timings are not comparable | `V026_PERF_SECS=600 tools/gate_v026.sh --only visual` |
| audio playback | no `/dev/snd` | run on a host with an audio device; engine_audio coverage here is structural only |

## District visual parity

Every district PNG currently in `captures/v026/` is a CPU vector greybox (or a vector route/cost
diagram). None is an engine frame, so none is a visual pass. The complete pose sets are in each
district's manifest; one command per manifest is shown below.

| district | engine-skipped poses | manifest | example command |
|---|---:|---|---|
| D1 `sheung_wan` | 6 / 6 | `captures/v026/sheung_wan/poses.json` | `cargo run --release -p GTCSA -- --screenshot captures/v026/sheung_wan/01_high_angle_market.png --quality performance --screenshot-size 1280x720 --no-hud --tod 21.0 --weather rain --exposure-lock 1.0 --cam-pos -256,7.8,-84 --cam-yaw -2.8633 --cam-pitch -0.42` |
| D2 `central` | 8 / 8 | `captures/v026/central/pose_manifest.json` (`precision_set`) | `cargo run --release -p GTCSA -- --screenshot captures/v026/central/01_axis_night.png --screenshot-size 1280x720 --quality performance --no-hud --cam-pos -55.0,1.65,132.0 --cam-yaw 0.0 --cam-pitch 0.02 --tod 21.5 --weather rain --exposure-lock 0.8` |
| D3 `admiralty` | 5 / 11 | `captures/v026/admiralty/pose_manifest.json` | `--cam-pos 236,1.7,112 --cam-yaw 3.1416 --cam-pitch 0.25 --screenshot captures/v026/admiralty/P0_kickoff_reference.png` |
| D4 `wan_chai` | 5 / 11 | `captures/v026/wan_chai/pose_manifest.json` | `--cam-pos 650,7.8,50 --cam-yaw 1.7798 --cam-pitch 0 --screenshot captures/v026/wan_chai/P6_in_traffic_observe.png` |
| D5 `mid_levels` | 5 / 5 | `assets/maps/hk_downtown/plan_v026/districts/mid_levels/district.json#precision_poses` | `--cam-pos 370,1.8,292 --cam-yaw -0.896 --cam-pitch 0.53 --screenshot captures/v026/mid_levels/backlit_low_angle.png` |

Already captured as vector only: D3 `precision_shaded_to_sunlit.png`, `precision_reverse_service.png`,
`precision_walkthrough.png`, `precision_signs_on.png`, `precision_signs_off.png`; D4
`precision_oblique_guideway.png`, `precision_reverse_service.png`, `precision_signs_on.png`,
`precision_signs_off.png`; D1 `route_capture.png`; D2 `street_ends.png`, `detail_overlay*`.
These remain design evidence, not rendered parity evidence.

## Signs-off

D3, D4 and D5 record a `signs_off` pose, but the build exposes **no sign-emission switch**; sign
ownership is a compile-time W3 pass. A GPU host cannot take a distinct signs-off frame without a new
runtime toggle. The pose is the same as signs-on (D3 `P5`, D4 `P5`, D5 `signs_off`); this item is
skipped for a missing feature flag, not only for a missing GPU.

## Other engine-only observations

| item | reason | pose / command |
|---|---|---|
| D3 U1 simultaneous traffic and X1 no-wrong-level turn | no engine run | `--cam-pos 148,15.8,151 --cam-yaw 1.0563` (`P8_u1_drive_start`), then replay the U1 drive route |
| D4 curved approach in traffic | no engine run | `--cam-pos 650,7.8,50 --cam-yaw 1.7798 --cam-pitch -0.25` |
| D1 aisle read through three overhead layers | no engine run | `--cam-pos -256,7.8,-84 --cam-yaw -2.8633 --cam-pitch -0.42` |
| D2 mission/arrest/vehicle-entry smoke | no engine run | start at `--cam-pos -55,1.65,132 --cam-yaw 0` then drive the D2 route |
| D5 uphill-entry / lower-exit and A-lane return drive | no engine surface | `--cam-pos 32,7.7,340 --cam-yaw 1.5708` then the D5 drive route |
