# captures/v031 — v0.3.1 visual evidence captures

This directory holds the fixed-pose v0.3.1 evidence frames. **No images are
committed by WS-P3E**; the directory only carries this note. The user runs the
capture harness on the GPU machine to populate it:

```bash
# 1. build the release binary
cargo build --release -p GTCSA --bin GTCSA

# 2. capture the 15 fixed poses (12 hero + rain/night variants + TAA/SSR comparisons)
tools/capture_v031.sh
# optional: tools/capture_v031.sh --only gucci_street --bin target/release/GTCSA
# optional: tools/capture_v031.sh --list

# 3. compute the visual gate metrics -> captures/v031/metrics.json + table
py -3 tools/visual_gate_metrics.py
```

Artifacts written here by the harness:

- `<name>.png` — one frame per pose (default `1920x1080`, Standard preset,
  `--tod 17.8 --weather clear --exposure-lock 1.0 --no-hud --pass-costs`).
- `logs/<name>.log` — per-shot stdout/stderr including `[pass-costs]` lines.
- `capture_manifest.json` — pose args, resolution, SHA-256 and byte size.
- `metrics.json` — per-image luminance / clipping / tiling metrics + gate
  verdicts from `tools/visual_gate_metrics.py`.

See `docs/v0.3.1-visual-evidence.md` for the before/after sheet, workstream
checklist, perf gate table and TAA decision box, and
`docs/v0.3.1-memory-budget.md` for the VRAM/RAM audit.
