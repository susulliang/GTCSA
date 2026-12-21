# GTCSA v0.2.12 — release-commit verification (`5f28f95`)

**GO.** `5f28f95e6a7a5e01254f94ce97529c07f08e1785` is the commit that should receive the tag. Everything
the release note claims measures out on this exact tree; the only thing I did not do here is re-run all
sixteen gates end to end (I re-ran the four that mattered plus the route; the rest are untouched by the
commit).

| | |
|---|---|
| Candidate | `5f28f95e6a7a5e01254f94ce97529c07f08e1785` — `release: v0.2.12` |
| Chain | `5f28f95` → `8df6179` (`cargo fmt --all, formatting only`) → `f17efae` (classify on node-cut windows) → `ad6d15f` → … → `2221b5e` |
| Release diff | `8df6179..5f28f95` = `CHANGELOG.md`, `Cargo.lock`, `Cargo.toml`, `tools/gate_full.sh`, `tools/gate_quick.sh`, `tools/gate_quick_tests.txt` — version strings, the changelog, and baseline/denominator comments and constants. No logic, no assets |
| `main` | `beded05cb43b62bbbc72165085b324c7b6cae1ff`, **ancestor** of the candidate (`git merge-base --is-ancestor` passes; 37 commits behind), so a fast-forward is safe |
| Tags | no `v0.2.12` locally or on origin (`git tag -l`, `git ls-remote --tags`) |

## Version

`Cargo.toml` `[workspace.package] version = "0.2.12"`; `Cargo.lock` reads `0.2.12` for `GTCSA`,
`engine_core`, `engine_audio`, `engine_physics`, `engine_render` (all five members inherit
`version.workspace = true`).

## Gates re-run on this commit

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | **0 hunks** — clean |
| `test-city-chunks` (previously red) | **358 passed, 0 failed, 1 ignored** (543 filtered) |
| `workspace-tests` (previously red) | **1 074 passed, 0 failed, 1 ignored, 1 075 discovered** — exactly `BASE_PASSING=1074 BASE_IGNORED=1 BASE_DISCOVERED=1075` |
| gold route test | `covered 697 m of 697 m in 93 s, 0 contact failure(s), worst offset 0.17 m, 0 step(s)`; sweep `0 uncovered, 0 out of tolerance, 0 gap(s)` |
| digest | single pin `0x4990_dca8_e804_b73a` in `walled_city.rs`, test green in the suite |

Re-ran because they failed on `ad6d15f`: fmt (124 hunks then, 0 now) and the two Rust suites. Python,
the plan validators, `regen`, `package` and `package-fresh` were green at `ad6d15f` and this commit changes
no code, only pins and comments.

## Changelog claims, measured

| Claim | Measurement |
|---|---|
| 983 drive / 281 foot / 147 stair spans | **983 / 281 / 147**, reproduced from `grade_spans()` with my own 1 m-station grading |
| Drive at or under 20 %, foot at or under 35 % | **0 drive spans over 20 %**, steepest drive **19.97 %** (`s:w175962017:0`); thresholds `MAX_DRIVE_GRADE=0.20`, `MAX_FOOT_GRADE=0.35`, `DRIVE_GRADE_WINDOW_M=5.0`, `STAIR_MIN_TREAD_M=0.10` present in the contract |
| Thinnest shipped tread 0.122 m | **0.122 m** (`s:w829736881:0`), recomputed as span run / ceil(span rise / 0.17) |
| Route 697 m in 93 s, 0 contact failures, 0 step defects, 683 m drive + 14 m pedestrian | matches the route test's own ledger, printed above |
| Suite 1074 / 1 / 1075 | matches |
| Digest pin, plaza datum, junction deck fixes | pin present; the datum/deck tests are inside the 358 that pass |

Nothing in the changelog is overstated on these numbers. The earlier 20.3–24.4 % overshoot I measured on
`ad6d15f` is gone at this commit: `f17efae` re-classifies on node-cut windows, and `8df6179` formats the
tree.

## Tag and fast-forward

```sh
git fetch origin
git checkout main
git merge --ff-only 5f28f95e6a7a5e01254f94ce97529c07f08e1785
git push origin main
git tag -a v0.2.12 5f28f95e6a7a5e01254f94ce97529c07f08e1785 -m "GTCSA v0.2.12 — the street document drives the city"
git push origin v0.2.12
git rev-parse v0.2.12^{}   # must print 5f28f95e6a7a5e01254f94ce97529c07f08e1785
```

Give the tag the explicit SHA rather than a branch name, so a later force-push of `v0212/integration`
cannot move it. `main` is a strict ancestor, so `--ff-only` will not create a merge commit; if it refuses,
stop — that means `main` moved and the release is no longer a fast-forward.
