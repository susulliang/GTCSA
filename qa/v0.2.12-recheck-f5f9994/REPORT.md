# GTCSA v0.2.12 — re-check of `f5f9994` (owner Q)

**Verdict: NO-GO.** The grade rule is real and measurably enforced, the lobby bug is genuinely fixed at
host level, and pose 02 now frames its subject. But `cargo test` is still red in the debug profile on the
cell digest, the gate's suite-total baseline is still stale, eight capture files added by this release are
still committed, pose 04 still does not show a stair flight, and the "275 stair sections" promise is only
partly true: at least one named stub has no measurable treads at all and several long, mostly-flat roads
were demoted and terraced at ~2 cm.

| | |
|---|---|
| Subject | `v0212/integration` @ `f5f9994e85dcd7eca49e29664e6ba38005ea86a9` |
| Parent | `f5f2d5084f58369da1a6fff960852427daca154b` — confirmed (`git log -1 --format=%P`) |
| Delta | 9 files, +699 / −148 (`git diff --stat f5f2d50..f5f9994`) |
| Fetch | `git fetch origin refs/heads/v0212/integration` → `f5f9994`, origin and the shared delta bundle agree (`git bundle verify` ok, prerequisite `f5f2d50`) |
| Host | Debian 13, 5 vCPU, 9 GB, `llvmpipe (LLVM 19.1.7) | Vulkan | Cpu`, Xvfb |
| Toolchain | `cargo 1.100.1`, `rustc 1.100.1`, `rustfmt 1.11.0-stable`, `--locked` |
| Binary | `target/release/GTCSA` built from this head; frame capture and the runtime ledger below come from it |
| Evidence | this directory (`frames/`, `lobby/`, `logs/`) |

Method note: the numbers below are measured, not read off the diff. Grades are recomputed with a window
algorithm written for this audit (`logs/grade_audit.py`); stair geometry is measured from the merged
`pavement`/`curb` meshes and the `support` trimesh; the cell digest is printed by a throwaway QA test that
calls the shipped `shipped_chunk_digest()`. That test and its `mod` line were removed before the gate ran,
so every gate number is from the unmodified head.

## 0. Ledger of the six claims

| Claim | Measurement | Verdict |
|---|---|---|
| `MAX_DRIVE_GRADE` 0.20 over a 5 m window | Independent recompute on the runtime document: **580 drive sections, 0 above 0.20**, worst **19.87 %** (`s:w1499800759:0`). Runtime report agrees: 271 demoted, 275 stair sections, steepest surviving 19.9 % | **PASS** |
| 271 carriageways demoted to foot | Runtime prints **271**; the commit message says 272 (off by one). Raw JSON before the plaza rebase measures **270** drive-tagged sections over 20 %; the rebase moves one across the line | **PASS with a doc error** |
| 275 stair sections with 0.17 m treads | 275 confirmed as a count. Geometry: see §2 — one sampled stub has **2 tread levels / 1 riser**, and long roads are terraced at **1.9–2.2 cm**, not 0.17 m | **PASS on count, FAIL on substance** |
| Steepest surviving drive 19.9 % | My own measure 19.87 % on the same section | **PASS** |
| Lobby `z`/`m` typing fixed | Host-level replay (real window, `xdotool`): lobby open, `Tab` to name, `z` `m` append → `TRAEZm`, lobby stays open, `Escape` closes. Unit test also passes | **PASS** |
| fmt fixed, ignore removed, one capture untracked | `minimap.rs:1811` hunk is gone (parent 5 diffs → head 4). `capture_roads_evidence` is env-gated; only the census `#[ignore]` remains (1). Paint manifest untracked — **but 8 other v0.2.12 capture files are still tracked** | **PARTIAL** |
| Per-profile pins `0xeec4…` (debug) / `0xd3bd…` (release) | Debug actually produces **`0xd3bd59253e713d15`** (3/3 runs) and so does release (3/3). `PINNED_DEBUG` is wrong; the debug test fails | **FAIL (blocker)** |

## 1. Drive-grade limit — measured, not read

Runtime ledger from the release binary (startup, `logs/runtime.log`):

```
[cq-streets] drive-grade limit 20%: demoted 271 carriageway(s) to stairs, 275 stair section(s),
             steepest surviving drive grade 19.9%
[city] cq_roads sections=894 spans=55467 asphalt=223732 pavement=184029 caps=5532
       support=771643 (exact=true) lanes=1081 exclusions=0
[city] cq_roads support deviation=0.0000 m uncovered_probes=0 max_step=4.000 m chord_error=0.000 m
```

Independent audit over the **post-rebase, post-demotion** document:

* `drive=580`, `over_20pct=0`, `stair_sections=275`, `worst_drive=19.87 % (s:w1499800759:0)`.
* Raw JSON before the rebase: 270 drive-tagged sections above the limit, 581 at/under, 42 drive sections
  within one percentage point of the boundary. The rebase flips exactly one of them, which is why the
  runtime demotes 271 while the raw document shows 270.
* `lanes` fell 1553 → **1081** and `asphalt` 385 887 → **223 732** tris: the demotion really removed
  carriageways from the render, the lane graph and the support, not just the tag.

This part of the release does what it says.

## 2. Stair geometry — measured on the merged meshes

Sampled flights (tread quads within the section corridor, risers from `pavement` + `curb`; support probed
by a vertical ray on the centreline, accepted only if it lands within 25 cm of a tread level):

| Section | Length | Rise | Tread levels | Median / max rise | Risers | Support on tread | Read |
|---|---|---|---|---|---|---|---|
| `s:w1025797972:0` | 71.5 m | 18.0 m | 128 | 0.150 / **0.169 m** | 253 | **7/7**, worst Δ 0.00 m | correct stair flight |
| `s:w923828989:0` | 54.3 m | 12.1 m | 49 | 0.116 / 0.150 m | 96 | 2/7, worst Δ 1.25 m | geometry present, collider does not follow |
| `s:w1413835646:0` | 74.8 m | 39.9 m | 153 | 0.159 / **4.689 m** | 304 | 4/7, worst Δ 0.96 m | 4.7 m band of treads missing (`107.0→111.7`) |
| `s:w59146720:0` (pose 04) | 137.0 m | 9.9 m | 81 | **0.019** / 0.019 m | 160 | 3/6, worst Δ 3.01 m | a 7 % road terraced at 1.9 cm, not stairs |
| `s:w951637977:2` (named stub) | 138.8 m | 24.9 m | **2** | 2.60 / 2.60 m | **1** | **0/6**, worst Δ 1.00 m | not built as steps at all |
| `s:w804790931:0` | 729.8 m | 7.9 m | 610 | 0.075 / 3.548 m | 1210 | 4/7 | long road, 3.5 m bands missing |
| `s:w809713498:0` | 623.5 m | 0.0 m | 417 | **0.022** / 0.163 m | 743 | 5/7 | flat walk path chopped into 2 cm steps |
| `s:w1218718264:0` | 581.1 m | 36.2 m | 541 | 0.079 / 0.167 m | 1101 | 5/7 | long road, soft terracing |

Aggregate: `stats.stairs = 38 912` treads across 275 sections. The builder works — `s:w1025797972:0` is a
textbook 0.15–0.169 m flight with the collider exactly on every tread — but the rule that decides *what is
a stair* is `max_grade` over a 5 m window, so a single steep segment turns a long gentle road into
"stairs". That is what happened to `s:w59146720:0` (137 m, 7 % net, 1.9 cm terraces) and to the 623 m
`s:w809713498:0` (0.0 m net rise, 417 terraces), and both lost `Access::Drive` for their whole length.
`s:w951637977:2` shows the opposite failure: it is counted in the 275 but exposes 2 tread levels and one
riser, with no support on its centreline.

I did not prove a hole here — the support probe can be fooled by a surface above or below the corridor —
but the two named stubs above are measured facts, and "every demoted section has tread-and-riser geometry
with a walkable support surface" is **not** established.

## 3. Gold route — drivability not proven, connectivity not severed

* **Data**: the captured streets are not carriageways by design — `s:w589450449:0` (pose 02, 邹容路) is
  `pavers_granite`, `access=foot`; `s:w59146720:0` (pose 04, 八一路) is now `stairs`, 92 % window grade.
  The gold route is a walk route with drive legs on the surrounding carriageways.
* **Connectivity**: the junction component containing `s:w589450449:0` is **630 sections, 425 drive / 205
  foot**, with surviving drive grades topping out at 19.8 %. The demotion did not cut the plaza block into
  islands; drive sections are still joined through the junctions.
* **Contact**: a taxi spawned on a shipped drive lane over the shipped support trimesh accelerated to
  5–7 m/s and covered 21.5 m with **100 % wheel contact** before my scripted lane-follower lost the route
  at a junction (it turned through ~144°, then stalled). That is evidence the tyres stand on the re-graded
  road, not evidence of an end-to-end drive.
* **Therefore**: I cannot sign "taxi enters, stays in contact, reaches the far end". The route is not
  *severed* in the data, but end-to-end drivability is **unverified**, and I will not call it a pass on a
  21 m run.

## 4. Per-profile digest pins — the debug pin is simply wrong

`cargo test -p GTCSA --bin GTCSA city_chunks::walled_city::tests::shipped_cells_are_byte_identical`:

| Profile | Runs | Result | Digest |
|---|---|---|---|
| debug | 3 | **FAIL** (pinned `0xeec4959f35561847`) | **`0xd3bd59253e713d15`** every run |
| release | 3 | ok (pinned `0xd3bd59253e713d15`) | `0xd3bd59253e713d15` every run |

So within one profile the digest is deterministic (3/3 identical in both), and across profiles on this host
there is **no float-path difference at all** — debug and release agree. The per-profile split is not
reproducible here, and the debug constant is stale: `cargo test` and the gate stay red. A structural digest
over millimetre-quantised positions and normals is `0x8273cd8935ff5657` in debug, which is the comparison I
would recommend shipping instead of raw `f32::to_bits()`, since a pin per profile is host- and
optimiser-dependent by construction.

## 5. Lobby name field — PASS at host level

Real window, real key events (`logs/lobby_host_check2.sh`; frames in `lobby/`):

1. `--lobby` opens the overlay: `GTCSA MULTIPLAYER LOBBY [M TO CLOSE]`, username `TRAE`, lobby id `1234`.
2. `Tab` → name field, `z`, `m` → username reads **`TRAEZm`**, overlay still open, no data lost.
3. `Escape` → overlay gone, game HUD back.

The unit test `hud_view::tests::lobby_name_field_types_z_and_m` also passes. This blocker is closed.

## 6. QA poses 02 and 04, re-shot with the printed poses

Poses are the ones the code prints (`v0212_qa_gate_frame_poses`):
`02 eye 433.10,87.45,734.00 look 424.64,86.34,724.84` · `04 eye 360.20,77.53,937.36 look 365.69,85.21,929.63`.
The capture log confirms the camera took those exact values (`[capture-cam] cam=Vec3(433.1, 87.45, 734.0)`).

* **02 — PASS.** The shop row is the subject: glass shopfronts with mullions, green awnings, fascia
  signage and base plinth on the right, granite plaza in front, viaduct pushed to the left edge instead of
  covering the frame. The old dark ribbed soffit is gone.
* **04 — FAIL.** The frame is a look-up at three towers with a smooth pavement corner at the bottom; no
  tread, riser or flight edge is visible. An extra diagnostic frame I shot from 14 m above the same foot,
  looking down (`frames/04-diag.png`), shows a flat tiled surface, not steps. This is consistent with §2:
  `s:w59146720:0` is a 7 % road terraced at 1.9 cm, so there is no visible flight to photograph at the
  printed pose. The old black ramp is gone, but the pose still does not show its subject.

## 7. Full gate and suites

`GTCSA_GATE_OUT=/tmp/qa-gate tools/gate_full.sh --keep-going` on the unmodified head:

| # | Gate | Result | Time | Evidence |
|---|---|---|---|---|
| 1 | `metamap-check` | PASS | 0.2 s | |
| 2 | `chunks-check` | PASS | 0.5 s | |
| 3 | `plan-validator` | PASS | 55.6 s | |
| 4 | `plan-exporter` | PASS | 0.2 s | |
| 5 | `python-tests` | PASS | 786 s | 147 tests OK, 1 skipped |
| 6 | **`rust-fmt`** | **FAIL** | 2.1 s | 118 hunks / 13 files; every file this head does not touch shows the identical hunks at `f5f2d50` (§8 #2) |
| 7 | **`test-city-chunks`** | **FAIL** | 276 s | 356 passed / **1 failed** / 1 ignored |
| 8 | `test-metamap` | PASS | 21.8 s | 57 tests |
| 9 | `test-lane-graph` | PASS | 9.3 s | 11 tests |
| 10 | **`workspace-tests`** | **FAIL** | 267 s | 899 passed / **1 failed** / 1 ignored before the run aborts; totals assert never reached its baseline |
| 11 | `check-all-targets` | PASS | 78 s | |
| 12 | `release-build` | PASS | 46 s | |
| 13 | `regen` (two offline rebuilds) | PASS | 120 s | digests + SVG bytes |
| 14 | `regen-self-test` (invalid plan must fail) | PASS | 72 s | |
| 15 | `package` | PASS | 8.9 s | |
| 16 | `package-fresh` (`git archive HEAD`) | PASS | 80 s | |

`gate_full: FAIL — 3 gate(s) failed, 0 skipped`, `GATE_EXIT=1` — **13/16, the same score as `f5f2d50`**.
Log: `logs/gate-full.log`, per-gate logs in `logs/gate-logs/`.

The single failing test in gates 7 and 10 is `shipped_cells_are_byte_identical` (§4). Because
`cargo test --workspace` stops at the first failing target, gate 10 only saw the GTCSA bin; the full suite
run separately with `--no-fail-fast` gives the real denominator:

| Target | Result |
|---|---|
| `GTCSA` bin (`src/main.rs`) | 899 passed, **1 failed**, 1 ignored |
| `GTCSA` `tests/perf_diagnostics.rs` | 15 passed |
| `engine_render` lib | 97 passed |
| `engine_render` `tests/exposure.rs` / `tests/flat.rs` | 4 / 3 passed |
| `engine_physics` lib | 27 passed |
| `engine_core` lib | 21 passed |
| `engine_audio` lib | 6 passed |
| doc-tests / `rig_character` | 0 |
| **Total** | **1 072 passed, 1 failed, 1 ignored, 1 074 discovered** |

The gate pins `BASE_PASSING=960 BASE_IGNORED=1 BASE_DISCOVERED=961`, so gate 10 fails on the denominator
even after the digest is fixed: +112 tests appeared and the constants were not raised in the same commit.
`capture_roads_evidence` is no longer `#[ignore]`d (only the census regeneration ignore remains), which is
the one piece of blocker 3 that did land.

## 8. The original five blockers

| # | Blocker at `f5f2d50` | At `f5f9994` |
|---|---|---|
| 1 | `shipped_cells_are_byte_identical` red in debug (stale pin) | **STILL OPEN** — different constants, same failure; debug = release = `0xd3bd…`, debug pin is `0xeec4…` |
| 2 | `cargo fmt --all -- --check` red (`minimap.rs:1811`) | **Fixed at that hunk.** The gate is still red on this host, but for a different reason: `rustfmt 1.11.0` reformats 118 hunks in 13 files, and every file this head does not touch shows the identical hunks at `f5f2d50` (`cq_shopfronts.rs` 50, `minimap_data.rs` 17, `bots.rs` 1, `character_choice.rs` 1, `minimap.rs` 5→4) — toolchain drift, not this head |
| 3 | Gate suite-total baseline stale (960/1/961) | **STILL OPEN** — `BASE_PASSING=960 BASE_IGNORED=1 BASE_DISCOVERED=961` are unchanged; the suite is now ~1 073 |
| 4 | Lobby `Z` closes the lobby | **CLOSED** (§5) |
| 5 | 25–100 % ramps still drivable | **CLOSED for the grade rule** (0 drive sections over 20 %, worst 19.87 %), with the stair-quality caveats in §2 |
| 6 | Committed capture binaries/JSON | **PARTIAL** — the paint manifest is untracked, but `captures/v0212-foliage/{cpu_contact_sheet.png,cpu_sha256.txt,report.md}` and `captures/v0212-shops/{capture_manifest.json,eye-corner.png,eye-row-fixture.png,eye-row-slope.png,report.md}` are still in the tree (`git diff --name-status 2221b5e f5f9994 -- captures`) |

## 9. Residual list

* **End-to-end drive unverified** (§3). The data is connected and the tyres stand on the road; nobody has
  driven the gold route through, and the stair streets cannot be driven at all by design.
* **Stair classification is too coarse** (§2): `max_grade` over a 5 m window demotes whole 600 m roads for
  one steep segment, terraces them at 2 cm, and strips their drive access. `s:w951637977:2` is counted as a
  stair with 2 tread levels and 1 riser.
* **Support coverage at the centreline** is 2/7, 3/6, 4/7 and 0/6 on four sampled flights. `support
  (exact=true) deviation=0.0000 m` is a global check that does not look at treads; a per-flight collider
  check is missing.
* **Formatted-for-an-older-rustfmt tree.** Any CI that floats `stable` will fail `rust-fmt` regardless of
  this head.
* **"1920×1080" frames are 1364×934** on this host (window clamped by the 1080p Xvfb screen); the labels
  are nominal. The previous baseline pack has the same property.
* Unchanged from the last round: no hardware-GPU evidence (lavapipe only), signals are data-only
  (`zebra=0 arrows=0 signals=0`), loot does not despawn, audio and multiplayer untested here.

## 10. What would flip this to GO

1. Re-pin the debug digest to the value the debug build actually prints (`0xd3bd…` here) or replace both
   constants with a quantised structural digest, then run `cargo test --workspace` green.
2. Raise `BASE_PASSING/BASE_IGNORED/BASE_DISCOVERED` in `tools/gate_full.sh` (or record the new
   denominator) so the gate's own contract can pass, and delete the eight committed capture files.
3. Make the stair rule local: only the steep window becomes steps, or the whole-road demotion must not
   strip drive from a road that is mostly flat; then re-measure `s:w59146720:0` and `s:w951637977:2`.
4. Re-shoot pose 04 from a pose that puts the flight in frame (or accept that there is no visible flight
   there and say so on the record).
5. One end-to-end drive + walk run of the gold route with a recorded start, end, contact count and street
   name at the stop, as the plan's `street-run` row asks.

## Appendix — reproduce

```sh
git worktree add -b qa/v0212-f5f9994 /tmp/qa-f5f9994 f5f9994
cd /tmp/qa-f5f9994 && cargo build --locked --release -p GTCSA --bin GTCSA
cp <baseline-pack>/v0212_capture.sh tools/ && cp <baseline-pack>/pose-manifest-source.json tools/v0212_poses.json
# poses 02/04 replaced with the values printed by v0212_qa_gate_frame_poses
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  ./tools/v0212_capture.sh --route cbd-gold --tag after2 --costs 0 --gpu-costs 0
GTCSA_GATE_OUT=/tmp/qa-gate ./tools/gate_full.sh --keep-going
cargo test -p GTCSA --bin GTCSA city_chunks::walled_city::tests::shipped_cells_are_byte_identical        # debug
cargo test --release -p GTCSA --bin GTCSA city_chunks::walled_city::tests::shipped_cells_are_byte_identical
python3 grade_audit.py assets/maps/chongqing_cbd/streets_v012.json   # logs/grade_audit.py
```

QA-only instrumentation (removed before the gate, never committed): a `qa_probe` test module that printed
the effective drive classification, measured treads/risers/support per flight, recomputed the cell digest,
and drove a taxi over the support trimesh.
