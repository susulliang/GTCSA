# GTCSA v0.2.12 — Final QA verdict (owner Q)

**Verdict: NO-GO.** The integration head is a large, mostly real improvement, but the repository's own
full gate is red at this commit, one pinned-digest test fails in the debug profile the suite uses, and
two gold-route capture poses no longer frame their subject. Details, evidence and the exact list of
blockers follow.

| | |
|---|---|
| Subject | `v0212/integration` @ `f5f2d5084f58369da1a6fff960852427daca154b` |
| Plan | `roadmaps/v0.2.12-implementation-plan.md` |
| Base | `2221b5e` (`origin/v0212/base`) |
| Parent chain | `f5f2d50` -> `3ecd8df` -> `63cfa08` -> `d2b4bbe` -> `c83d2c2` -> six `v0212/*` merges -> `1d47752` |
| Host | Debian 13, 5 vCPU, 9 GB, `llvmpipe (LLVM 19.1.7, 256 bits) | backend Vulkan | Cpu`, Xvfb `:99` |
| Toolchain | `cargo 1.100.1`, `rustc 1.100.1`, `--locked` |
| Binary | `target/release/GTCSA`, `sha256 ced565483be0c2013469ef5b322664f19119e4671ec79f04dd000728c845be7e` |
| Evidence root | this directory (`after/`, `baseline/`) |

## 0. Identity check (do this before arguing about anything else)

* `git ls-remote origin 'refs/heads/v0212*'` already returned `f5f2d50...` for `v0212/integration`, so the
  shared bundle was **not** needed for the fetch. I still verified it: `git bundle verify
  v0212-integration-from-base.bundle` -> *ok*, `list-heads` -> `f5f2d5084… refs/heads/v0212/integration`,
  prerequisite `2221b5e`. Bundle and origin agree, so no "we tested a different tree" ambiguity.
* **Correction to the brief:** this is *not* "6 commits over `2221b5e`".
  `git rev-list --count 2221b5e..f5f2d50` = **28** commits; `--first-parent` = **11** (six workstream merges +
  `c83d2c2`, `d2b4bbe`, `63cfa08`, `3ecd8df`, `f5f2d50`); `--no-merges` = **21**. The "6" matches the six
  `v0212/*` merge commits only. Nothing wrong with the tree — the commit count in the hand-off was wrong.
* `2221b5e` is a direct descendant of `beded05` (the plan commit that my Wave-0 baseline captured), so the
  before/after comparison is same-lineage.

## 1. Full gate — FAIL (3 of 16 gates)

`tools/gate_full.sh --keep-going` on this head:

| # | Gate | Result | Time | Evidence |
|---|---|---|---|---|
| 1 | `metamap-check` | PASS | 0.3 s | |
| 2 | `chunks-check` | PASS | 0.7 s | |
| 3 | `plan-validator` | PASS | 60.9 s | |
| 4 | `plan-exporter` | PASS | 0.5 s | |
| 5 | `python-tests` (`tools/tests`) | PASS | 806.8 s | 147 tests, 1 skip |
| 6 | **`rust-fmt`** | **FAIL** | 2.6 s | `Diff in crates/engine_render/src/minimap.rs:1811` |
| 7 | **`test-city-chunks`** | **FAIL** | 322.1 s | 350 pass / **1 fail** / 2 ignored |
| 8 | `test-metamap` | PASS | 20.3 s | 57 tests |
| 9 | `test-lane-graph` | PASS | 8.7 s | 11 tests |
| 10 | **`workspace-tests`** (totals asserted) | **FAIL** | 221.4 s | 892 pass / **1 fail** / **2 ignored** |
| 11 | `check-all-targets` | PASS | 82.2 s | |
| 12 | `release-build` | PASS | 7.2 s | |
| 13 | `regen` (two offline rebuilds) | PASS | 121.3 s | digests + SVG bytes |
| 14 | `regen-self-test` (mutation: invalid plan must fail) | PASS | 59.7 s | |
| 15 | `package` | PASS | 11.3 s | |
| 16 | `package-fresh` (`git archive HEAD`) | PASS | 83.7 s | |

`gate_full: 13 passed, 3 failed, 0 skipped` — `GATE_EXIT=1`. Ledger and per-gate logs:
[gate-full.log](after/meta/gate-full.log), [gate-logs/](after/meta/gate-logs).

### 1.1 The failing test is the digest pin, and the pin is simply wrong

```
thread 'city_chunks::walled_city::tests::shipped_cells_are_byte_identical' panicked at
crates/GTCSA/src/city_chunks/walled_city.rs:2172:9:
assertion `left == right` failed: the 42 shipped cell meshes changed
  (digest 0x1016cf77c978b1c5, profile pinned 0x92c14f1e785ac20f)
```

I then ran the same test in the release profile:
`cargo test --release -p GTCSA --bin GTCSA city_chunks::walled_city::tests::shipped_cells_are_byte_identical`
-> **ok**, digest `0x1016cf77c978b1c5`.

So **debug and release produce the identical digest** `0x1016cf77c978b1c5`, and `PINNED_DEBUG`
(`0x92c14f1e785ac20f`) is stale. That invalidates the comment added in `f5f2d50`'s parent: there is no
optimiser/FMA divergence between profiles on this host — the two-profile pin was introduced to absorb a
value that was never re-measured after the plaza-datum re-grade, and it hides the drift instead of
exposing it. `PINNED_RELEASE` is correct; `PINNED_DEBUG` must be replaced with `0x1016cf77c978b1c5`
(and the comment corrected), otherwise `cargo test` — the command the whole workflow uses — stays red.

### 1.2 The gate's own totals assertion can no longer pass

`tools/gate_full.sh` pins `BASE_PASSING=960`, `BASE_IGNORED=1`, `BASE_DISCOVERED=961` and documents that
*a larger suite also fails* unless the baseline is raised in the same commit. This head adds ~99 tests and
**a second `#[ignore]`**:

| Target | Live result |
|---|---|
| `GTCSA` bin (`src/main.rs`) | 892 passed, **1 failed**, **2 ignored** |
| `GTCSA` `tests/perf_diagnostics.rs` | 15 passed |
| `engine_render` lib | 97 passed |
| `engine_physics` lib | 27 passed |
| `engine_core` lib | 21 passed |
| `engine_audio` lib | 6 passed |
| `engine_render` `tests/exposure.rs` / `tests/flat.rs` | 4 / 3 passed |
| doc-tests and `rig_character` | 0 |
| **Total** | **1065 passed, 1 failed, 2 ignored, 1068 discovered** |

Wave-0 baseline was 966 passed / 0 failed / 1 ignored (967). Ignored tests now:
`city_chunks::slice_build::city_generate_tests::regenerate_city_census` (pre-existing, intended) and
`city_chunks::cq_roads::tests::capture_roads_evidence` (**new**, writes PNGs into `captures/v0212-roads`).
The new ignore is legitimate housekeeping, but it silently changes the denominator; the gate constants and
`tools/gate_quick_tests.txt` were not updated in the same commit, so the gate fails before it can even
report totals. Exact totals log: [suite-totals.log](after/meta/suite-totals.log).

### 1.3 `cargo fmt --check` fails

One hunk: `engine_render/src/minimap.rs:1811` (`build_label_candidates` call should be one line).
Cosmetic, but it is a release gate and it was green at `2221b5e`.

## 2. Other suites

| Suite | Command | Result |
|---|---|---|
| Workspace (debug, no-fail-fast) | `cargo test --locked --workspace --no-fail-fast` | 1065 pass, 1 fail, 2 ignored (see §1.2) |
| Python repo suite | `python3 -m unittest discover -s tools/tests` | **147 tests OK (1 skipped)**, 912 s |
| Street compiler | `python3 -m unittest tools.cq_streets.tests.{test_bake,test_contract,test_fetch}` | **62 tests OK**, 9.3 s |
| Release pin | `cargo test --release … shipped_cells_are_byte_identical` | ok (digest `0x1016cf77c978b1c5`) |

`tools/tests` is unexpectedly slow (15 min) but green; `test_bake` includes the determinism trio
(`bake_twice_is_byte_identical`, `permuted_snapshot_is_identical`, `committed_outputs_match_a_fresh_bake`)
and the projection/one-way controls (`swapped_axes_is_rejected`, `oneway_minus_one_travels_backwards`).

## 3. 12-frame capture run (my runner, same route as Wave 0)

`tools/v0212_capture.sh --route cbd-gold --tag after` -> **12 frames, 0 failures**, same adapter as the
baseline (llvmpipe), same quality/tod/weather/warmup. Full manifest: [manifest.json](after/meta/manifest.json).

| Frame | SHA-256 (after) |
|---|---|
| `01_monument_chaotianmen_1280x720` | `4a4b9c02bf9f86558294ad13475cce83039cfb4a8b4534a4d828a7727c0a0f44` |
| `01_monument_chaotianmen_1920x1080` | `68fc8a4d2c9ef73252e7e2b66f78942b6a59d4648f0ba19d81a16606a321fba3` |
| `02_shop_street_linjiang_1280x720` | `9bbaeb0022112115490d76f9e18018a26c5662c519f44c0853e265575e0ea1fb` |
| `02_shop_street_linjiang_1920x1080` | `86537536fcbc3e25b33231312a62f06c39b1b66a074571787f29bcfbd5ac24f6` |
| `03_junction_wusi_youqing_1280x720` | `d26af3fe9d7713de9f5e8aea5732d8f6692f0b1d2d4dae3ebc82ad9cdd60ed72` |
| `03_junction_wusi_youqing_1920x1080` | `c894d3562c04d4488de05458ed2dc6e72531736f1b72331a960a405f0cfd1427` |
| `04_sloping_side_street_1280x720` | `05c34dad173fafec01075794f47d1249abb66b6e680a4e87eae4cf5a99b39af6` |
| `04_sloping_side_street_1920x1080` | `148e94fdb1244345e8006ff12748971bb32dcd9d0861ef832f355ed48ff03a3d` |
| `05_stacked_crossing_jiabin_1280x720` | `150ed14477b96b27488bd8ed09085f40b0df55512a0630f9e2034a0ccde84af4` |
| `05_stacked_crossing_jiabin_1920x1080` | `6b6f8f3a898796b63f40d4e3b07f7320ad1aef2d88f7ce286c7040e57d76f673` |
| `01_monument_chaotianmen_night_1280x720` | `6beb206229ba17410ff83112c28b339365a5f9478fa75972b15489cede9de3de` |
| `02_shop_street_linjiang_wet_1280x720` | `22ec6bb7592d6c83e4eb61b28791939d6b75f09c3e0d29f47ab5aefef80ca696` |

Frames: [after/frames](after/frames) · baseline: [baseline/frames](baseline/frames).

**Baseline coverage caveat:** the Wave-0 pack kept 7 of its 12 PNGs (all five 1280x720 gold frames plus the
night and wet controls); the five 1920x1080 baselines were not retained, even though `frames.sha256` lists
their digests. The delta table below is therefore 1280-only — there is no 1920 baseline to diff against.

### 3.1 Pixel deltas vs my Wave-0 baseline (same poses, same backend)

| Pose | mean abs Δ (0–255) | pixels changed >12/255 | luma before -> after |
|---|---|---|---|
| 01 monument | 29.97 | 60.9 % | 85.9 -> 101.3 |
| 01 night | 11.46 | 39.9 % | 22.4 -> 29.0 |
| 02 shop street | 44.65 | 65.2 % | 74.7 -> **48.3** |
| 02 shop street wet | 40.28 | 61.8 % | 73.2 -> **52.0** |
| 03 junction | 49.62 | 75.2 % | 70.0 -> 91.6 |
| 04 sloping side street | 80.49 | 75.2 % | 112.7 -> **54.7** |
| 05 stacked crossing | 24.22 | 48.5 % | 136.7 -> 148.8 |

Deltas of this size are expected: the whole ground/street layer changed owner. What matters is *what*
changed, and three things do:

1. **Real streets now exist and are grounded.** `03_junction` goes from a blown-out white plate with
   floating buildings to an asphalt carriageway with white edge lines, a centre line, granite paving,
   lane paint, curbs and buildings that sit on the ground. `04` goes from a featureless white plane to a
   shadowed asphalt slope. This is the release's headline win and it is real.
2. **Two of five gold poses no longer show their subject.**
   * `02_shop_street_linjiang`: the near half of the frame is a dark, ribbed, corrugated-looking surface
     that hides the shop row entirely (see [crop02_fg](after/crops/crop02_fg.png)). Camera is 1.78 m above
     the new deck at that XZ, so this is not "camera under the road" — it is new in-world geometry in front
     of the lens.
   * `04_sloping_side_street`: the frame is ~70 % one dark asphalt ramp with smeared shadow stripes; the
     "sloping side street" reads as a black wall (luma 112.7 -> 54.7).
   * `05_stacked_crossing_jiabin` does show a deck and terraced retaining walls, but not a legible
     over-above-street crossing at the pose.
   Evidence value of the three poses is therefore reduced; the *files* changed, the *subject* did not survive.
   This is a capture-harness problem (poses authored against the old flat ground), not necessarily a world bug —
   but it is exactly the "gold route" evidence the plan asks Q to sign off.
3. **Shadow/lit balance moved a lot.** Dark asphalt (metallic 0, low roughness per the paint spec) plus CSM
   at 13:30 makes several shots read much darker; at `04` the asphalt is nearly black. Acceptable as
   direction, but it needs an art look before it is quoted as "release screenshots".

### 3.2 Deterministic cost/draw numbers (host-side, adapter-independent)

| Pose | world draws before | world draws after | visible before | visible after |
|---|---|---|---|---|
| 01 | 729 | 972 | 162 | 211 |
| 02 | 729 | 972 | 157 | 201 |
| 03 | 729 | 972 | 103 | 144 |
| 04 | 729 | 972 | 179 | 226 |
| 05 | 729 | 972 | 137 | 178 |

`+243 world draws (+33 %)`. In-game totals at the capture camera:
`road_tris=1431757`, physics road-support trimesh `tris=1027823` (`installed=true`), deck structure
`246892`, asphalt `385887`, pavement `197073`, paint `8436` strokes, shopfronts `600` tris, facade variants
`18420` tris. Wall-clock ms doubled (p95 428->770, 269->566, 267->482, 246->430, 208->398) but the baseline
was measured on a *different* sandbox, so **do not quote those milliseconds as a regression**; the draw and
triangle counts are the honest comparison, and they say the new producers roughly tripled road geometry.
The plan's §9 cost gate (matched hardware, 600 frames, 3 runs, Metal) remains unproven by anyone.

## 4. Conformance table — the seven producers

All numbers below are from the actual `--screenshot` run at this head
([runtime-smoke.log](after/meta/runtime-smoke.log), [02 log](after/logs/02_shop_street_linjiang_1280x720.log)).

| # | Producer | Present | Consumed at runtime (evidence) | Verdict |
|---|---|---|---|---|
| 1 | **Street document** (`tools/cq_streets` -> `assets/maps/chongqing_cbd/streets_v012.json`, 2.3 MB) | yes, compiler + manifest + coverage + debug SVG + unresolved CSV + 4 overpassql queries | `[cq-streets] document … sections=894 junctions=403 names=116 frontages=5 envelopes=894 crossings=0 data_gaps=1`; drives mesh (`cq_roads`), physics support (`support trimesh installed=true`), ground grade (`ground grade samples=26076`), current-street/minimap labels, shopfronts, paint | **PASS** |
| 2 | **Roads / geometry / support** (`cq_roads.rs`) | yes | `cq_roads sections=894 spans=55467 asphalt=385887 pavement=197073 caps=5466 support=1027823 (exact=true) lanes=1553 exclusions=0`; `support deviation=0.0000 m uncovered_probes=0 max_step=4.000 m chord_error=0.000 m bevels=252`; `decks … 188 sections, piers=2248, retaining_walls=22496` | **PASS** (with grade caveats, §7) |
| 3 | **Paint** (`cq_road_details.rs`) | yes, + `streets_v012_paint_manifest.json` | `cq paint strokes=8436 zebra=0 arrows=0 signals=0 diagnostics=406`; two paint materials bound and drawn; visible white edge lines + centre line in frame 03 | **PARTIAL** — lane paint ships; **0 zebra, 0 arrows, 0 signals** (documented data gap), and 406 diagnostics are logged but not resolved (mostly `stop bar … station_out_of_range` and `… is uncontrolled`) |
| 4 | **Shopfronts** (`cq_shopfronts.rs`) | yes | `cq shopfronts batches=27 bays=44 tris=600 hard_panels=11 signs=22 clear_paths=5 skips=0`; 11 hard panels registered as live destructibles (`shop_hard_panel=11`) | **PASS** on wiring; **not visible** in the one pose that should show them (frame 02) |
| 5 | **Facade variants** (`cq_facade_variants.rs`, `cq_fv_*` materials, `tools/cq_fv_bake.py`) | yes | `36 chunks / 56 variant buildings (15 pinned, 83 outside core) -> 185 batches, 18420 tris; retail_high_rise=5 office=19 older_mixed_use=13 civic_hillside=19`; materials registered before massing, LOD group capped at `CQ_HIGH_DETAIL_DIST` | **PASS** — four recipe families on the gold slice, six-building composition gate is a test |
| 6 | **Foliage** (`foliage_cq.rs`, leaf atlas, masked shadows, tier hysteresis) | yes | `tree_leaf_cards=29` live destructible batches; alpha-test leaves cast masked shadows through the new `csm_masked_pipeline`; `TIER_HYSTERESIS = 0.14` applied via `renderer.set_lod_hysteresis`; frame 01/after shows thin cutout leaves with sky gaps instead of the old ellipsoids | **PASS** |
| 7 | **Map / input** (`minimap_data.rs`, `engine_render/minimap.rs`, `hud_view.rs`, host hook in `main.rs`) | yes — host hook **is** applied (not just the patch doc) | `[minimap] roads=612 buildings=139 districts=60 markers=14 overview_roads=612`; `M` -> centered overlay (`minimap_full`), `Z` -> lobby, old fixed toggle retired; single reducer `reduce_map_key` used by both the winit event path and the polled path | **PASS** with one focus bug (§6.5) |
| 7b | **Perf rules** (LOD hysteresis, masked shadow pipeline, cutout culling) | yes | `lod.rs` sticky tiers + `shadow.rs` masked depth variant + `renderer.rs` per-material masked shadow batching; delta counts above show they are active (shadow_draws 49–233) | **PASS** |

**Legacy street mesh / development selector.** `GTCSA_STREETS=legacy` is the documented selector
([mod.rs:66-69](file:///tmp/qa-v0212/crates/GTCSA/src/city_chunks/mod.rs#L66-L69)) and the default run does
**not** draw it (`compiled=true`, no `cq streets (legacy)` line in any of the 12 logs). One deviation to
record: `mod.rs:2179` falls back to `geography_cq::street_mesh()` when the document is missing *or when
`cq_roads::build_network` returns `Err`* — i.e. the legacy mesh is also reachable without the selector, via
a silent-ish degradation (one `eprintln!`). The plan does allow "invalid/missing CQ package -> diagnostic +
matched legacy bundle", so the missing-document half is sanctioned; the `build_network` error half can mask
a real geometry regression on a *valid* document and should be a hard failure outside the selector.

## 5. Destruction — real bursts, five target families

Runtime (`--test-shatter`, shop pose) and unit tests, both against the real `HybridPhysicsWorld`:

```
[cq-destruction] live CQ batches=728 … by material: city_wall_stone=35 concrete_board=44
concrete_panel=144 gate_timber_door=8 … planter_stone=1 shop_hard_panel=11 hedge=2
tree_leaf_cards=29 stone_cladding=26 podium_stone_cladding=151 …
[cq-capture] burst batch=61 pos=(556.56, 99.56, 362.38) rounds=26 breached=15 smashed=26 debris=134
[cq-capture] batch=61 material=Stone style=ChipAndBreach tris=334->13901 hole=true
```

| Target | Evidence | Opens? |
|---|---|---|
| Ming-Qing city wall | `for_city_wall()`; `a_rifle_burst_still_opens_the_city_wall_and_gate_door` (30 hits); 35 live `city_wall_stone` batches | **yes** |
| Closed gate door | same test (4 hits); 8 live `gate_timber_door` batches; `gate doors collide through their breachable batch` | **yes** |
| Shop panel | `for_shop_hard_panel()`; `a_rifle_burst_opens_a_gold_route_shop_hard_panel` (12 hits on the shipped plan's own panel); 11 live `shop_hard_panel` batches | **yes** |
| Facade | facade-variant policy test asserts `policy.label != "concrete_default"`; runtime burst hit a `podium_stone_cladding`/`stone_cladding` shell and opened it (`hole=true`) | **yes** |
| Planter | `v028_foliage_hard_props_are_live`; live `planter_stone=1`, `hedge=2` | **yes** |
| `concrete_default` fallback | **not present anywhere** in the runtime destruction log or the policy table; every family carries a named profile (`city_wall_stone`, `gate_timber_door`, `shop_hard_panel`, `tree_leaf_cards`, …) | **none** |

Post-burst frame: [shatter02.png](after/destruction/shatter02.png); log: [shatter02.log](after/destruction/shatter02.log).
Note this pose is the same one whose framing is poor (§3.2), so the hole is visible only as debris at the
facade base — the assertion that matters is the log line, not the pixels.

## 6. Adversarial checks

| Check | Result | Evidence |
|---|---|---|
| 6.1 Pinned digests (release) | **PASS** — `0x1016cf77c978b1c5` | [release-pin.log](after/meta/release-pin.log) |
| 6.1 Pinned digests (debug, the suite's profile) | **FAIL** — same digest, wrong constant | §1.1 |
| 6.1 Per-profile pin justified? | **NO** — both profiles agree; the two-constant design hides drift | §1.1 |
| 6.2 Mutation tests | **PASS** — `regen-self-test` (invalid plan must fail, never print pass); python mutation tests (negative `run_m`, station mismatch); `swapped_axes_is_rejected`; `oneway_minus_one_travels_backwards`; `permuted_snapshot_is_identical` | gate ledger #14, `tools/tests`, `tools/cq_streets/tests` |
| 6.3 Debug palettes left behind | **PASS in code** — no `debug_palette`/`harlequin` symbol; the six-hue albedo was replaced (`make_cq_proc_textures.py:929`). **Watch item:** the right-hand podium in frame 03 is a 4-colour diagonal mosaic that reads harlequin-ish at gameplay distance ([crop03_right](after/crops/crop03_right.png)); it is a texture, not a debug table | greps + crop |
| 6.4 Floating / unsupported geometry on the gold route | **PASS on the road system** — support is *exact* (`support=1027823 (exact=true)`, `deviation=0.0000 m`, `uncovered_probes=0`), and `chord_error=0.000` at `max_step=4.000 m`; `22496` retaining walls close at-grade drops. **Not proven for props/facades** — no automatic float test exists; the pose-02/04 surfaces are unexplained by any log line I could attribute | runtime logs |
| 6.5 Hole/seam > 2 cm | **PASS** — `chunk_seams_share_one_vertex_and_agree_within_two_centimetres` (民族路 crosses x=384), `SEAM_TOLERANCE_M = 0.02`, runtime `support deviation 0.0000`; raw pavement-to-road step is the designed `−GUTTER_DROP + CURB_RISE − WALK_FALL ≈ 0.11 m`, not a seam | tests + constants |
| 6.6 Labels correct on stacked crossings | **PASS** — `stacked_crossing_uses_height_and_heading_not_the_lower_deck` (deck 220 m -> 沧白路, 211.5 m -> 民族路), `cq_minimap_labels_read_the_reconciled_street_grade` (every one of >100 CQ labels within 1.0 m of its section grade), `no_junction_across_levels`, `stacked_crossing_is_not_a_junction` | `minimap_data.rs`, `test_bake.py` |
| 6.7 `M`/`Z` behind pause | **PASS** — `map_focus()` returns `Pause`/`Journal`/`BuyMenu`/`Menu`/`Editor` before `Play`, reducer returns `Defer`, so nothing fires behind an overlay; `physical_key_replay_toggles_once_in_event_and_polled_paths` | `main.rs:5611`, `hud_view.rs:4336-4378` |
| 6.8 Lobby **name** typing | **FAIL (new bug)** — `map_focus()` maps the *name* field to `MapFocus::Lobby` (it only checks `lobby_focus_code`). With `Tab` on the name field, pressing `z` hits `(Lobby, Z) => CloseLobby`: the lobby closes and the typed name is lost. `m` is safe (`Defer` -> text handler). Room-code field is safe. Plan §8 requires "text field owns printable keys while typing, including `m`/`z`" | `main.rs:5611-5632`, `hud_view.rs:110` |
| 6.9 Captures not committed | **FAIL** — `git diff --name-status 2221b5e f5f2d50` adds `captures/v0212-foliage/{cpu_contact_sheet.png,cpu_sha256.txt,report.md}`, `captures/v0212-shops/{eye-corner,eye-row-fixture,eye-row-slope}.png` + `capture_manifest.json` + `report.md`, and `captures/v0212/paint/capture_manifest.json` (5 PNG + 2 JSON). `.gitignore` line 59 ignores `captures/v0212/` and line 64 ignores `captures/v0212-foliage/cpu/*.png` — the paint manifest is tracked anyway. Historical precedent (v0.2.1 dropped its screenshots) says these do not belong in the release tree | `git diff --name-status` |
| 6.10 Mirror config not committed | **PASS** — no `.cargo/config.toml` tracked, no `target/`, no `.rlib`/`.so` | `git ls-files` |
| 6.11 Docs/README/hints updated for M/Z | **PASS** — `README.md:169`, `hud_view.rs:3216,3593,3665`, `main.rs:1656` all say `M`=map, `Z`=lobby | greps |

## 7. Compromises — what I accept and what I do not

The run itself prints the numbers, so this is not hearsay:

```
[cq-streets] plaza datum core=25.0 m radius=200.0 m target=81.02 m cut_cap=12.0 m points=99
             max_correction=13.50 m at s:w589450449:0 clamped_sections=10 steep_sections=5
[cq-streets] plaza datum cap: … needs -18.4 m, applied 12.0 m, residual -6.4 m of OSM grade  (×10,
             residuals -2.3 … -10.4 m)
[cq-streets] plaza datum residual: 27% / 31% / 25% / 92% / 100% ramps to meet the square
```

| Compromise | My reading | Release impact |
|---|---|---|
| **Ten stair/steep streets clamped at the plaza datum, 2.3–10.4 m of real fall discarded** | **Acceptable.** A 12 m cap around a 25 m authored square is a defensible design decision, it is logged per way, and every dropped metre is attributed to a named section. It is a *documented* departure from OSM grade, not a silent one. | Cosmetic/semantic: some approaches are shallower than reality |
| **Five ramps still 25–100 % to meet the square** | **Not acceptable as-is.** A 92 % and a 100 % "ramp" is a wall (45°), and it sits next to the gold route — `s:w1413835646:0` (53.5 % measured in-document) is 11 m from the `04` camera, `s:w1500997786:0` (43.7 %) is 22 m from `02`. Inside the shipped slice, **32 sections exceed 20 % grade**, worst 134.7 % (6.8 m long, `access=drive`); across the whole document 42 sections exceed 30 %. A drivable 53° asphalt stub is not Chongqing-steep, it is broken data, and the player controller/physics has no documented max-slope behaviour to contain it. | **Blocker-class art/geometry defect** unless the affected ways are demoted to walk-only and marked "authored steep", or the clamp is made monotone |
| **No OSM crossing nodes -> no zebra, no signals in-world** | **Acceptable for release, with a label.** The data gap is machine-verified (`data_gaps=1`, `osm_crossing_nodes absent`, "604 way elements and no node elements"), the bake "emits no zebra, stop line or arrow rather than invent one", and runtime confirms `zebra=0 arrows=0 signals=0`. Inventing paint would be worse. | Ships as "paint v1, no crossings" — must not be described as a finished junction |
| **Loot still non-despawn** | **Acceptable.** Pre-existing, unrelated to this release's scope, no regression introduced here. | Note in known-issues only |

Two more findings that belong in this section because they are quality trades, not bugs:

* **406 paint diagnostics** — a mix of `stop bar … station out of range` and `… is uncontrolled: no tagged
  signal and no reviewed override` on the 403 junctions. "Reported, not resolved" is acceptable as a
  diagnostic design; it is **not** acceptable if release notes claim paint/signals are complete.
* **Facade/shop density is small**: 44 shop bays, 56 variant buildings, 600 shop triangles. Fine for a
  vertical slice; it does not support a "shopping street" claim on its own.

## 8. Blockers (must fix before any GO)

1. **`shipped_cells_are_byte_identical` fails in debug** — stale `PINNED_DEBUG`. Debug and release both
   yield `0x1016cf77c978b1c5`; replace the constant and delete the "optimiser schedules it differently"
   rationale, which the measurement contradicts. This alone makes `cargo test` and `gate_full` red.
2. **`cargo fmt --all -- --check` fails** — `engine_render/src/minimap.rs:1811`.
3. **Gate suite-total baseline is stale** — `BASE_PASSING/BASE_IGNORED/BASE_DISCOVERED` = 960/1/961 vs live
   1065/2/1068, plus the new `#[ignore]` on `capture_roads_evidence`. The gate's own contract says a larger
   suite must fail; either raise the constants in the same commit or the gate can never pass again.
4. **Lobby name field: `Z` closes the lobby** — `map_focus()` must treat "username focused" as `LobbyText`.
   One-line fix, but it is a data-loss input bug on a row the plan explicitly tests.
5. **Five 25–100 % ramps at the plaza rim, two of them within 11–22 m of gold poses** (and 32 sections
   >20 % grade, worst 134.7 % with `access=drive`). Needs demotion to walk-only/steep-authored, or a
   documented walkable cap, before the gold route can be signed.
6. **Committed capture binaries/JSON** (§6.9) — remove from the release tree per the repo's own precedent.

## 9. Residual risks (not blockers, but do not claim them away)

* **No hardware-GPU evidence.** Every frame here is lavapipe. The plan's §9 cost gate (matched Metal,
  600 frames, 3 runs, ≤10 % p95) is **not** satisfied by this pack and cannot be on this host.
  The deterministic draw/triangle growth (+33 % draws, 1.43 M road tris, 1.03 M-tri physics support trimesh)
  is the part I *can* stand behind, and it is a real budget risk.
* **Pose validity**: 2 of 5 gold poses (02, 04) no longer show their subject; 05 is marginal. The capture
  runner is fine, the pose manifest is stale. Re-author poses against the new grade before quoting frames.
* **Unexplained near-field surface at pose 02** (dark ribbed plane obscuring the shop row). I could not tie
  it to a log line; it is either a shop canopy/awning at camera height or a deck edge. It needs an owner.
* **Signals are data-only.** `SignalPlan`s compile and are tested, but nothing in-world consumes them
  (`signals=0`, no traffic adapter), so the plan's §5 "visible head + stop constraint from one controller"
  is a module capability, not a shipped feature.
* **Suite side-effects** (pre-existing): `engine_render/tests/exposure.rs` and `massing_proto.rs` rewrite
  committed capture files during `cargo test`, so a green run still leaves a dirty tree. I restored nothing
  in my scratch worktree; the release tree itself was never written to.
* **Audio** untested (no `/dev/snd`); **multiplayer/SFU** untested (out of scope for this head, no protocol
  change). `tsc`/`wrangler` were not re-run because `workers/gtcsa-sfu` is unchanged by this branch.

## 10. What I would need to flip this to GO

1. Green `tools/gate_full.sh` on a rebased head: fmt fixed, both digest pins correct, gate totals raised
   (or the new ignore justified in `gate_quick_tests.txt`).
2. `Z` fix in the lobby name field + one host-level replay test for "type `mz` into the name".
3. Steep-way disposition: either clamp the five ramps to a walkable grade and demote >40 % drive sections,
   or publish them as authored stair streets and prove the player can traverse them.
4. Re-shot gold poses 02/04/05 (same runner), with the new frames showing their subject, plus one night and
   one wet control — then I re-run this exact pack and diff against the hashes in §3.
5. Captures removed from the tree.

With 1–3 done the verdict flips on evidence; 4–5 are release hygiene I would also insist on.

## Appendix — reproduce this pack

```sh
git worktree add -b qa/v0212-f5f2d50 /tmp/qa-v0212 f5f2d5084f58369da1a6fff960852427daca154b
cd /tmp/qa-v0212
cargo build --locked --release -p GTCSA --bin GTCSA
# QA-owned files, intentionally not committed:
cp <baseline-pack>/v0212_capture.sh tools/ && cp <baseline-pack>/pose-manifest-source.json tools/v0212_poses.json
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  ./tools/v0212_capture.sh --route cbd-gold --tag after --bin ./target/release/GTCSA
GTCSA_GATE_OUT=/tmp/qa-gate ./tools/gate_full.sh --keep-going
cargo test --locked --workspace --no-fail-fast
cargo test --locked --release -p GTCSA --bin GTCSA city_chunks::walled_city::tests::shipped_cells_are_byte_identical
python3 -m unittest discover -s tools/tests
python3 -m unittest tools.cq_streets.tests.test_bake tools.cq_streets.tests.test_contract tools.cq_streets.tests.test_fetch
./target/release/GTCSA --map chongqing_cbd --screenshot /tmp/shatter.png --screenshot-size 1280x720 \
  --warmup 20 --tod 13.5 --weather clear --cam-pos 550,100.9,349 --look-at 564.7,97.9,379 --test-shatter
```

Host prerequisites installed for this run (absent in a bare sandbox): `build-essential`, `pkg-config`,
`libasound2-dev`, `libdbus-1-dev`, `libxkbcommon-dev` + `libxkbcommon-x11-0`, `libwayland-dev`,
`libx11-dev`, `libxcursor-dev`, `libxi-dev`, `libxrandr-dev`, `libvulkan-dev`, `mesa-vulkan-drivers`
(lavapipe ICD), `vulkan-tools`, `xvfb`, `xkb-data`.

