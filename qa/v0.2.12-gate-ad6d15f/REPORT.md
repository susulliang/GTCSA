# GTCSA v0.2.12 — gate re-check of `ad6d15f` (owner Q)

**Verdict: NO-GO.** The digest, the captures, both QA poses and the stair rework all measure out. What
does not: the gate is red on `rust-fmt` (124 hunks, 6 of them added by this head), the suite-total re-pin
sits behind it and will go red as soon as the format is fixed, **8 of 962 drive spans measure 20.3–24.4 %**
on the runtime document, and my own support query on the gold route misses 8 of 696 samples where the
integrator's nearest-height query reports none.

| | |
|---|---|
| Subject | `v0212/integration` @ `ad6d15f4d326bc333ed6bdfd52445948d518dfbb` |
| Parent | **`5659382`**, not `f5f9994` — this head is **4** commits over `f5f9994` (`6e91a84`, `2733b90`, `5659382`, `ad6d15f`), so the brief's "parent `f5f9994`" is wrong |
| Fetch | `git fetch origin refs/heads/v0212/integration` → `ad6d15f`; delta bundle `v0212-integration-ad6d15f.bundle` verifies against prerequisite `f5f9994` |
| Delta | 13 files, +1 326 / −824, plus 8 capture files deleted and `.gitignore` grown |
| Host | Debian 13, 5 vCPU, 9 GB, `llvmpipe`, Xvfb, `rustc 1.100.1`, `rustfmt 1.11.0` |
| Evidence | `frames/` (12 captures + hashes), `logs/` |

## 0. Claim ledger

| Claim | Measurement | |
|---|---|---|
| 962 drive / 307 foot / 128 stair spans | My independent walk of `section.grade_spans()` reproduces **962 / 307 / 128** exactly; 206 mixed ways; 30 ways fully demoted | PASS |
| 200 mixed ways | **206** | claim understated, harmless |
| No drive span above 20 % | **8 drive spans over the limit** on the runtime document: 20.33 %, 21.03 %, 21.12 %, 21.14 %, 21.43 %, 23.81 %, 24.17 %, 24.42 %. The raw JSON gives the same 24.42 % for `s:w809889613:0`, so this is geometry, not my sampler | **FAIL** |
| Steepest drive 20.0 % | 24.4 % (`s:w809889613:0`, 176.5–182.9 m station) | **FAIL** |
| Thin treads ≥ 0.10 m, thinnest 0.122 m | 八一路 `s:w59146720:0`: 10 m of steps in one span, treads measured **0.126–0.250 m**, rise 0.169 m. 民权路 `s:w804790931:0`: 60 m of steps, 0.159 m median. 702 路 `s:w1025797972:0`: 0.327 m. Nothing under 0.10 m | PASS |
| 623 m and 730 m roads no longer terraced at centimetres | `s:w809713498:0` has **0 stair spans** (was 417 terraces at 2.2 cm); `s:w804790931:0` keeps 60 m of steps out of 730 m and the rest is a smooth band (max level change 0.026 m over 623 m = continuous slope, not steps) | PASS |
| Gate 15/16, only totals left | 15/16; fmt is the failure, totals is masked (see §3) | **FAIL** |
| Single digest pin `0x4990dca8e804b73a` in both profiles, 3/3 | Debug **2/2** and release **2/2** pass, and the probe prints `shipped_digest=0x4990dca8e804b73a` in debug. Structural (1 mm-quantised) digest `0x808bcbc188847619` | PASS |
| Eight capture files deleted | Foliage (3) and shops (5) are gone; `git ls-files \| git check-ignore --stdin` is **empty** (exit 1) | PASS |
| Pose 04 at `349.31,84.57,931.96 → 361.95,83.26,931.62` | The gate test prints exactly those numbers; the re-shot frame shows **treads and risers** as bands up the slope (`frames/04_sloping_side_street_1280x720.png`) | PASS |
| Gold route 697/697 m, zero contact failures | My assembly gives the same 697 m (683 m drive + 14 m walk). Traversal finishes; **8 of 696 support samples miss** my ±0.60 m / ±1.20 m window (worst 0.85 m) and one 11.4 m surface break at 488 m on `s:w59146720:1` reads as a bridge edge | **not reproduced** |

## 1. The grade claim, measured twice

Runtime document, my own 1 m station sampling of every span, steepest ≥5 m window:

```
[qa] spans drive=962 foot=307 stairs=128; mixed_ways=206; demoted_ways=30;
     drive_over=8 foot_odd=5 stair_odd=0; worst_drive=24.42% (s:w809889613:0 at 0)
[qa] DRIVE OVER s:w809889613:0 0..210   at 24.42% (doc 18.85%)
[qa] DRIVE OVER s:w1324296534:1 30..327 at 23.81% (doc 17.43%)
[qa] DRIVE OVER s:w59146709:0   0..64   at 24.17% (doc 19.46%)
[qa] DRIVE OVER s:w1283609381:5 879..915 at 21.43% (doc 17.72%)
[qa] DRIVE OVER s:w1562233440:0 0..45   at 21.12% (doc 18.80%)
[qa] DRIVE OVER s:w59146751:0   0..60   at 21.03% (doc 15.65%)
[qa] DRIVE OVER s:w804790948:0  0..186  at 21.14% (doc 16.88%)
[qa] DRIVE OVER s:w1300942270:0 0..29   at 20.33% (doc 19.96%)
```

The doc's own number for these spans is lower every time, and the difference is not my sampling: the
**raw** `streets_v012.json` gives 24.42 % for `s:w809889613:0` at the same 176–183 m window and 24.33 % for
`s:w59146709:0`. So the spans were graded on a profile that the shipped geometry does not have — the
plaza-datum rebase that produces the runtime document moves y after the classification runs. Five foot
spans show the same effect (36–42 % where the doc says 30–32 %), and none of the 128 stair spans has the
problem. The fix is ordering, not a new threshold: classify after the rebase, or re-run the classification
on the compiled document.

Eight spans at 20.3–24.4 % is not a broken map — a taxi takes 24 % — but it is exactly the invariant the
release claims, and it is the one number in the hand-off that does not survive an independent recompute.

## 2. Gold route

My harness assembles the same four ways (`w1358370847`, `w589450449`, `w1413835647`, `w59146720`),
**697 m: 683 m drive then 14 m of steps**, and walks it at 1 m spacing against a bucketed ray/triangle
query on the shipped support mesh:

```
[qa] route 351 points, 697 m; drive leg 683 m, walk leg 14 m
[qa] wall 11.36 m at 488 m on s:w59146720:1 (Drive)
[qa] traverse samples=696 misses=8 worst_gap=0.85 m max_step=11.36 m step_defects=1
```

* It does not stall: every station resolves and the walk ends at the top of 八一路.
* Eight samples (1.1 %) have no support inside my 0.60 m (drive) / 1.20 m (walk) window, worst 0.85 m.
  Their harness accepts the *nearest* surface to the path height and reports 0; mine rejects a surface
  more than 0.60 m off, so the two are not measuring the same thing.
* The single 11.36 m jump at 488 m is a bridge edge (the deck ends and the ground is 11 m below). It is
  the stacked crossing working as designed, but a route that crosses it should keep the deck under the
  centreline for more than one sample; at 1 m spacing it does not.

I cannot sign "zero contact failures" at my threshold, and I will not call the 0.85 m gaps floating
geometry without a second look — but "697/697 m, zero failures" is the integrator's own query, not an
independent one.

## 3. Full gate

| # | Gate | Result | Time | Evidence |
|---|---|---|---|---|
| 1 | `metamap-check` | PASS | 0.2 s | |
| 2 | `chunks-check` | PASS | 0.6 s | |
| 3 | `plan-validator` | PASS | 60 s | |
| 4 | `plan-exporter` | PASS | 0.2 s | |
| 5 | `python-tests` | PASS | 835 s | |
| 6 | **`rust-fmt`** | **FAIL** | 2.3 s | 124 hunks / 13 files |
| 7 | `test-city-chunks` | PASS | 234 s | 358 tests, 1 ignored |
| 8 | `test-metamap` | PASS | 19 s | 57 tests |
| 9 | `test-lane-graph` | PASS | 7 s | 11 tests |
| 10 | `workspace-tests` | PASS | 283 s | **1 074 tests, 1 ignored** — but see the masking below |
| 11 | `check-all-targets` | PASS | 69 s | |
| 12 | `release-build` | PASS | 48 s | |
| 13 | `regen` | PASS | 127 s | digests + SVG bytes |
| 14 | `regen-self-test` | PASS | 63 s | |
| 15 | `package` | PASS | 12 s | |
| 16 | `package-fresh` | PASS | 83 s | |

`gate_full: FAIL — 1 gate(s) failed, 0 skipped` — **15/16**, and the failing gate is not the one the brief
predicted.

**The totals check never ran.** `check_workspace_baseline` is invoked only when `FAILED == 0`
(`gate_full.sh:296`), so with `rust-fmt` red first, gate 10 reports PASS with 1 074 tests while
`BASE_PASSING=960 BASE_DISCOVERED=961` are still in the file. Fix the format and the totals gate will turn
red at 1 074 against 960 until the release commit re-pins it. So the remaining gate delta is **two** classes,
not one: fmt, and the totals re-pin behind it.

**Is the fmt delta this head's fault?** Partly. The tree has 118 hunks that are pure `rustfmt 1.11.0` drift
— every one of them is present at `f5f9994` (and `f5f2d50`) for files this head does not touch
(`cq_shopfronts.rs` 50, `hud_view.rs` 17, `minimap_data.rs` 17, `minimap.rs` 4, …). This head adds **6**:
`mod.rs` goes from 0 hunks to 7 and `cq_roads.rs` from 9 to 16, measured with the same rustfmt on the
parent and the head. So: format the two touched files, and the gate either needs a pinned rustfmt or a
one-time `cargo fmt` of the tree; either way `cargo fmt --check` must be green for a GO.


## 4. Poses

The code prints, and the capture log confirms, `02 eye=433.10,87.45,734.00 look=424.64,86.34,724.84` and
`04 eye=349.31,84.57,931.96 look=361.95,83.26,931.62`. Frame 04 is the first version of that pose that
shows the subject: level treads with shadowed risers climbing left-to-right, the carriageway to the right
and the towers behind. Frame 02 is unchanged from the last round and still frames the shop row.

`frames/frames.sha256` carries all twelve hashes; the "1920×1080" frames are 1364×934 on this host because
the window is clamped by the 1080p Xvfb screen.

## 5. What is left

**Blocking:**

1. **`rust-fmt`.** 124 hunks; 6 of them are this head (`mod.rs` 0→7, `cq_roads.rs` 9→16 under the same
   rustfmt), the rest is `rustfmt 1.11.0` drift that predates `f5f2d50`. Format the tree (or pin the
   formatter) so `cargo fmt --check` is green.
2. **The totals re-pin.** Masked right now, red the moment fmt passes: 1 074 passing / 1 ignored against
   `BASE_PASSING=960`, `BASE_DISCOVERED=961`, and the quick-gate denominator in
   `tools/gate_quick_tests.txt`. The release commit is expected to re-pin all three.
3. **Classify after the rebase.** 8 drive spans at 20.3–24.4 % and 5 foot spans at 36–42 % ship steeper
   than the rule they claim. One ordering change, then the same test proves it.
4. **Re-run the route with an independent support query.** Either their nearest-height query is too
   forgiving or the 8 misses are real; at 0.60 m the answer is not "zero".

**Not blocking:** 206 mixed ways vs 200 in the note; the 11.4 m bridge-edge discontinuity; the "1920"
frame size.

## Appendix — reproduce

```sh
git worktree add -b qa/v0212-ad6d15f /tmp/qa-ad6d15f ad6d15f
cd /tmp/qa-ad6d15f && cargo build --locked --release -p GTCSA --bin GTCSA
cargo test -p GTCSA --bin GTCSA v0212_qa_gate_frame_poses -- --nocapture   # the printed poses
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  tools/v0212_capture.sh --route cbd-gold --tag ad --costs 0 --gpu-costs 0
for i in 1 2; do
  cargo test -p GTCSA --bin GTCSA city_chunks::walled_city::tests::shipped_cells_are_byte_identical
  cargo test --release -p GTCSA --bin GTCSA city_chunks::walled_city::tests::shipped_cells_are_byte_identical
done
git ls-files | git check-ignore --stdin    # empty
GTCSA_GATE_OUT=/tmp/qa-gate-ad tools/gate_full.sh --keep-going
```

The QA probe module (span grading, tread measurement, digest, route traversal) was added in the throwaway
worktree and deleted before the gate ran; it is not part of the head.
