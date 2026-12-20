# GTCSA v0.2.10 — release evidence

Release commit `adb06a3` (annotated tag `v0.2.10`). Two patches integrated on `ffc988e`
(`Merge pull request #2 from dotpyu/codex/cq-stone-detail`, i.e. v0.2.9 tag `a80f10e` plus PR #2).

## 1. Base verification

| item | value |
| --- | --- |
| base ref | `origin/main` |
| base commit | `ffc988e3b9941c48eb29685127847a975d9d029a` |
| base tree | `eaf3a5a9a79c331e2422dbd6fbcb64afbcae0f6e` |
| base parents | `a80f10e` (tag `v0.2.9`), `095f8c6` (PR #2 head) |
| `v0.2.9` tag object | `84c5146` → `a80f10e` |

`origin/main` was fetched with tags before any work; it pointed at `ffc988e` and the clone was
shallow at that commit (6 reachable commits). The clone was unshallowed before the branch pushes so
the ancestry checks below are real graph checks, not grafted ones.

## 2. Patch verification

| patch | sha256 | bytes | commits | expected result |
| --- | --- | --- | --- | --- |
| `v0210-stone-compat.patch` | `83ead2f2a7a5f85108b5ed2eb492f21a0eeebd867510cbdd38b71b3c9f8c8ac6` | 8,012,431 | 2 | tree `eb47e08fb8cf03fd0d2b82e35dfd4e15a159ef8c` |
| `v0210-perf.patch` | `edbd7ee2a482232be32985d8364f47560ffff4c816eb1cc51bbafacbc9ddaf59` | 50,047 | 3 | — |

Both digests matched the task statement (`sha256sum`), and the stone patch reproduced its
advertised tree exactly:

```
git rev-parse HEAD^{tree}   # after git am of v0210-stone-compat.patch
eb47e08fb8cf03fd0d2b82e35dfd4e15a159ef8c
```

`git am --3way` applied both mailboxes with **no conflict and no conflict marker**: the perf patch
touches `crates/GTCSA/src/main.rs`, `crates/engine_render/{flat,renderer}.rs`,
`crates/GTCSA/src/city_chunks/{mod,walled_city}.rs` and its doc, so `geography_cq.rs` (stone only)
and the perf modules are disjoint. The overlap the task warned about does not exist on this base:
the tree after both patches is exactly the perf branch tree plus the stone changes
(`git diff --stat FETCH_HEAD HEAD` lists only the ten stone files). `chunk_lod` (perf) and the five
`v0210_*` guards (stone) therefore both survive untouched, and the workspace suite exercises both
at once — the city_chunks filter runs 266 tests with the walled-city LOD rules and the stone guards
in the same binary.

Integration history on top of `ffc988e`:

```
968289b test(cq): v0.2.10 stone-detail compatibility pass
61e7322 docs(cq): correct the v0.2.10 test count wording
4b0e858 render: expose frame triangle, batch and cull-time stats for headless captures
5b738a4 render: cut walled-city draw cost with chunk-grid LOD and block culling
b5a0dd1 docs: record the v0.2.10 walled-city performance pass
9ec9329 chore(cq): keep the v0.2.10 lavapipe captures out of the release tree
adb06a3 release: v0.2.10
```

## 3. Captures kept out of the release tree

The stone patch committed four 1280x720 lavapipe frames under `captures/v0210/` (6.4 MB). No test
reads them — `tools/v0210_stone_capture.sh` regenerates them and the committed
`captures/v0210/capture_manifest.json` carries the pose, byte size and SHA-256 of each frame — so
`9ec9329` drops the PNGs, keeps the manifest and adds `captures/v0210/*.png` to `.gitignore`.

The frames themselves were hashed from the delivering sandbox before the drop; each hash equals the
value the committed manifest records:

| frame | bytes | sha256 |
| --- | ---: | --- |
| `monument_square.png` | 1,585,959 | `26355cdaa3d65bd27987c6a31b9cf195c5ca6001dc253c45535d0ab66532289f` |
| `plaza_paving.png` | 1,704,831 | `1388c3048c531fb3a23c70457bf9cfdd53229b886c1948c40c50e3d8c06f45b2` |
| `burst_monument_stone.png` | 1,678,716 | `e30c0a2b986bfec6b32a8b5513c35a0a2cfffc6dce2a4a726edd59a2ec4847c1` |
| `burst_plaza_granite.png` | 1,705,146 | `5203df6ccfd551500954791d2851338ac4a7d7e9a16c4136c5447b578ef8f3e8` |

Performance-pass frames (960x540, HUD off, one frame after an 8-frame warm-up) stay in the
delivering sandbox; plaza and gate are byte-identical before and after, which is the claim the
release makes about close-range parity:

| pose | before sha256 | after sha256 |
| --- | --- | --- |
| plaza | `5a18846ce85951bc25a4cd4c5903659fa22641c8b201accb3580cc8091c2c74e` | `5a18846ce85951bc25a4cd4c5903659fa22641c8b201accb3580cc8091c2c74e` |
| gate | `d1cef599b09255c95b90e7f48c677bce09317fd025c1d6c7a9be5f4c39fff678` | `d1cef599b09255c95b90e7f48c677bce09317fd025c1d6c7a9be5f4c39fff678` |
| canyon | `f80fe865a4c6fc499be95f5618403eaff5ac44a77559a7c932534232a2e40ff1` | `67fe39f09a527a43b6ccf4ff4cefd9c4bd0d7360a1029e43fe90491f5b363cb2` |
| overview | `2a1e3c00bea53dbf9b6b7b56f858ea98e6f695f3990c523714c1dc9308cb8c55` | `4025dbedd6267be92653fdb7842ebee9388803215f83a122373fb612fb0d011a` |
| Hong Kong (control) | `c2571f8e43e4b01ea0cf46efbb5426f59d13f85c67a28789a4aa1a229868534c` | `0adee0d40af96311e5182b43df58b4dc3497597ddd3364c9bf83d0e67e3f94ea` |

## 4. Release commit contents

- `cargo fmt --all` produced no diff; `cargo fmt --all -- --check` clean (also gate `rust-fmt`).
- `Cargo.toml` `[workspace.package] version = "0.2.10"`; `Cargo.lock` bumps exactly the five
  workspace packages (`GTCSA`, `engine_audio`, `engine_core`, `engine_physics`, `engine_render`)
  from `0.2.9` to `0.2.10`; no `0.2.9` string remains in the lock.
- CHANGELOG gains the 0.2.10 entry: the stone-detail compatibility update with the five guards and
  the corrected tread test, and the render-performance pass (wall/street/ground render blocks,
  grid-derived LOD distances, shadow budget) with the measured triangle reductions.
- Baselines re-pinned in the same commit: `BASE_PASSING 949 -> 960`, `BASE_DISCOVERED 950 -> 961`
  (`BASE_IGNORED` stays 1) in `tools/gate_full.sh`; the matching `FULL_SUITE_*` denominators in
  `tools/gate_quick.sh`; and the `tools/gate_quick_tests.txt` denominator `949 -> 960`
  (961 discovered, `237 tests selected in 52 filtered runs`, still `SELECTION_TOTAL=237`).

Measured suite on the release commit: **960 passed, 0 failed, 1 ignored, 961 discovered** across 13
suites. The `+11` over v0.2.9's 949/1/950 is six stone-compatibility tests and five performance
tests; nothing was removed, renamed or newly ignored.

## 5. Full gate ledger

`tools/gate_full.sh --keep-going` on `adb06a3`, `GTCSA_GATE_OUT=/tmp/v0210-gate-run2`. Every gate
passed; nothing was environment-skipped.

| gate | result | time | tests |
| --- | --- | ---: | --- |
| `metamap-check` | PASS | 227 ms | — |
| `chunks-check` | PASS | 529 ms | — |
| `plan-validator` | PASS | 55,340 ms | — |
| `plan-exporter` | PASS | 236 ms | — |
| `python-tests` | PASS | 787,685 ms | `tools/tests` suite |
| `rust-fmt` | PASS | 1,941 ms | — |
| `test-city-chunks` | PASS | 194,429 ms | 266 passing, 1 ignored |
| `test-metamap` | PASS | 22,383 ms | 57 passing |
| `test-lane-graph` | PASS | 10,127 ms | 11 passing |
| `workspace-tests` | PASS | 223,096 ms | 960 passing, 1 ignored (baseline asserted: 960 + 1 = 961) |
| `check-all-targets` | PASS | 9,372 ms | — |
| `release-build` | PASS | 6,048 ms | `cargo build --locked --release` |
| `regen` | PASS | 119,286 ms | two isolated trees byte-identical, 10 SVGs byte-identical |
| `regen-self-test` | PASS | 59,695 ms | invalid fixture still fails loud |
| `package` | PASS | 10,562 ms | packaged boot resolves every map input |
| `package-fresh` | PASS | 86,163 ms | `git archive HEAD` fresh-checkout packaged run |

```
gate_full: 16 passed, 0 failed, 0 gate(s) environment-skipped, 0 test(s) environment-skipped
gate_full: PASS - 16 gate(s) passed, 0 environment-skipped
```

The gate still names what it does not cover: visual/physical parity needs a hardware GPU and the
ten-minute matched `--stats --perf` run against `target_look`, and audio playback is structural
only (`/dev/snd` absent on this host).

### Environment note (why the first run failed, and what fixed it)

The first full run on this host failed two gates, both for one missing runtime library, not code:

```
gate_package: FAIL - the packaged boot needs X11 runtime libraries that are not installed:
gate_package:   libxkbcommon-x11.so.0 (package libxkbcommon-x11-0)
```

`tools/gate_package.sh` refuses to treat that as a skip, by design. The release workflow's own
`Install Linux system dependencies` step installs the same package (`libxkbcommon-x11-0`), so the
host was brought up to the workflow's dependency set (build-essential, pkg-config, libdbus-1-dev,
libasound2-dev, libxkbcommon-dev, libxkbcommon-x11-0, libwayland-dev, libx11-dev, libxcursor-dev,
libxi-dev, libxrandr-dev, libvulkan-dev, mesa-vulkan-drivers, xvfb) and the whole gate was re-run
from scratch. The ledger above is that single uninterrupted run; there is no partial-run evidence.

Host: Debian GNU/Linux 13, rustc/cargo 1.100.1, Python 3.13.5, lavapipe
(`/usr/share/vulkan/icd.d/lvp_icd.json`). No discrete GPU: frame times are shape evidence, the
triangle/draw counters are deterministic.

## 6. Release

Tag push `v0.2.10` triggered `release.yml` (`.github/workflows/release.yml`, `on: push: tags: v*`).

| item | value |
| --- | --- |
| workflow run id | `50689132734` |
| run event / ref | `push` / `refs/tags/v0.2.10` |
| run conclusion | **success** — icons, verify workspace, four builds, publish |
| release id | `490496339` |
| release | `v0.2.10`, not draft, not prerelease, target `main` |
| published | 2026-12-20T23:16:22Z |
| url | https://github.com/susulliang/GTCSA/releases/tag/v0.2.10 |

Four assets, all `state=uploaded`:

| asset | bytes | size |
| --- | ---: | ---: |
| `GTCSA-macos-arm64.tar.gz` | 418,255,098 | 398.9 MiB |
| `GTCSA-linux-x64.tar.gz` | 419,805,343 | 400.4 MiB |
| `GTCSA-linux-arm64.tar.gz` | 419,808,242 | 400.4 MiB |
| `GTCSA-windows-x64.zip` | 420,890,773 | 401.4 MiB |

The archives are ~400 MiB each because they carry `assets/` whole, as the workflow packages by
directory.

Refs after the release:

```
refs/heads/main                 adb06a31371da2620f6335a86947fb8ac848d8ab
refs/heads/chongqing/playable   adb06a31371da2620f6335a86947fb8ac848d8ab
refs/heads/cbd-facades          adb06a31371da2620f6335a86947fb8ac848d8ab
refs/tags/v0.2.10               0f0997db0ad2fe063e9487dece6cda4b75e31b30   (annotated tag object)
refs/tags/v0.2.10^{}            adb06a31371da2620f6335a86947fb8ac848d8ab   (release commit)
```

`main` and `v0.2.10^{}` both point at `adb06a3`, the release commit. `main` was fast-forwarded from
`ffc988e` (`ffc988e..adb06a3`) and `chongqing/playable` plus `cbd-facades` from `a80f10e`
(`a80f10e..adb06a3`); `git merge-base --is-ancestor` confirms both bases are ancestors, and every
push was accepted as a fast-forward.

## 7. Credential hygiene

The supplied token was used only as an HTTP basic credential for three pushes (main + two
branches, then the tag) through an ephemeral `GIT_ASKPASS` script created with `mktemp` inside a
single command and removed in that same command:

```
AP=$(mktemp /tmp/.gtcsa-askpass.XXXXXX)
printf '#!/bin/sh\ncase "$1" in *[Uu]sername*) ... ; *) ... "$GIT_PUSH_TOKEN" ;; esac\n' > "$AP"
chmod 700 "$AP"
GIT_PUSH_TOKEN=… GIT_ASKPASS="$AP" GIT_TERMINAL_PROMPT=0 git push origin …
rm -f "$AP"
```

Each push command printed `askpass removed: YES`, and a follow-up `ls /tmp/.gtcsa-askpass.*`
returned no leftovers. The token was never written to `.git/config`, a credential helper, a
`~/.netrc`, the environment of a persisted shell, or any file in the repository or the shared
directory; `git remote -v` still carries the plain HTTPS URL with no embedded credential. Read-only
`gh`/API queries for the run and release used a per-process `GH_TOKEN` environment variable, never
a stored login (`gh auth status` still reports no logged-in host afterwards). Treat the token as
spent: it appeared in the task text and in these command lines and should be revoked once the
release is signed off.

