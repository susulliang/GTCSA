#!/usr/bin/env python3
"""v0.3.1 WS-P3E: static visual-gate metrics for fixed-pose captures.

Reads PNG/JPEG captures from a directory (default ``captures/v031``) and writes
``metrics.json`` plus a readable table. Pure PIL + stdlib (no numpy): the 2D
FFT used for the tiling check is a small radix-2 Cooley-Tukey implementation on
a 256x256 luminance crop, so a run over ~15 1080p captures takes well under a
minute.

Per image
---------
* ``resolution``            W x H and megapixels.
* ``luma_mean`` / ``luma_median``  Rec.709 luma on gamma-encoded sRGB in 0..1.
* ``blown_pct``             % pixels with luma > 0.98 (highlight clipping).
* ``crushed_pct``           % pixels with luma < 0.02 (crushed shadows).
* ``p5`` / ``p95`` / ``dynamic_range``  luma percentiles (p95 - p5).
* ``saturation_mean``       mean HSV saturation (max-min)/max.
* ``colourfulness``         Hasler & Suesstrunk (2003) colourfulness metric.
* ``tiling_score``          FFT peak-to-background power ratio on the bottom
                            40% ground region, downsampled to 256x256,
                            high-pass filtered (luma minus Gaussian blur r=6 to
                            remove smooth lighting gradients), Hann windowed,
                            DC/low-frequency disk (r < 4 bins) excluded. A
                            periodic paving grid concentrates energy in a few
                            peaks, so a clean non-repeating ground stays low
                            while a checkerboard/tile grid spikes.
                            ``tiling_energy_top8`` is the fraction of total
                            spectral power held by the 8 strongest bins.
                            ``tiling_peak_period_px`` reports the dominant
                            period in source pixels of the 256x256 crop (useful
                            to tell a 2 m tile grid from a 10 m macro repeat).
                            If the FFT path fails, an autocorrelation proxy is
                            used instead and ``tiling_method`` says so.

Gates (look-dev hypotheses, calibrate on the first real GPU capture set)
------------------------------------------------------------------------
* blown   : blown_pct < 0.5 % on sunset hero shots (all shots except the
            ``night_*`` and ``*rain*`` variants).
* crushed : crushed_pct < 8.0 % on every shot.
* tiling  : tiling_score < 80.0 on every shot (see TILING_GATE below).
            Baseline v0.3.0 screenshots in docs/screenshots score 173-623 on
            this metric; recalibrate the gate on the first real-GPU capture set.

Usage
-----
  py -3 tools/visual_gate_metrics.py [--dir DIR] [--out metrics.json]
                                     [--table-out table.md]
                                     [--only name[,name...]]
                                     [--blown-gate 0.5] [--crushed-gate 8.0]
                                     [--tiling-gate 80.0] [--no-fail]

Exit codes: 0 = all gates pass (or --no-fail), 1 = a gate failed,
            2 = usage / no images found.
"""
from __future__ import annotations

import argparse
import cmath
import json
import math
import sys
from pathlib import Path

from PIL import Image, ImageFilter

# --- Gate thresholds (hypotheses; see docs/v0.3.1-visual-evidence.md) -------
BLOWN_GATE_PCT = 0.5
CRUSHED_GATE_PCT = 8.0
# Provisional tiling gate: high-pass FFT peak power / mean background power
# (low-frequency disk r < 4 excluded). The v0.3.0 baseline screenshots in
# docs/screenshots measure 173-623 (period 13-18 px in the 256 crop, i.e. the
# repeating paving grid); 80 sits below all of them. This is a hypothesis:
# recalibrate against the first real-GPU captures/v031 set and record the
# measured values in docs/v0.3.1-visual-evidence.md.
TILING_GATE = 80.0

BLOWN_LUMA = 0.98
CRUSHED_LUMA = 0.02
TILE_REGION = 0.40  # bottom fraction of the frame used for the tiling check
TILE_N = 256  # FFT crop size (power of two)
TILE_MIN_RADIUS = 4.0  # bins excluded around DC (window mainlobe)

IMAGE_SUFFIXES = {".png", ".jpg", ".jpeg", ".webp"}


def is_sunset_hero(name: str) -> bool:
    """Sunset hero shots get the blown-highlight gate; variants are exempt."""
    lower = name.lower()
    return not (lower.startswith("night") or "night" in lower or "rain" in lower)


def percentile_from_hist(hist: list[int], total: int, q: float) -> float:
    """Luma value at quantile q (0..1) from a 1024-bin histogram."""
    target = q * total
    acc = 0
    last_bin = len(hist) - 1
    for i, count in enumerate(hist):
        acc += count
        if acc >= target:
            return i / last_bin
    return 1.0


def image_metrics(path: Path) -> dict:
    im = Image.open(path)
    width, height = im.size
    rgb = im.convert("RGB")
    raw = rgb.tobytes()
    n_px = width * height

    # --- single pass: luma histogram, blown/crushed, saturation, colourfulness
    hist = [0] * 1024
    blown = 0
    crushed = 0
    sat_sum = 0.0
    rg_sum = yb_sum = rg_sq = yb_sq = 0.0
    r_b = raw[0::3]
    g_b = raw[1::3]
    b_b = raw[2::3]
    inv255 = 1.0 / 255.0
    for r8, g8, b8 in zip(r_b, g_b, b_b):
        r = r8 * inv255
        g = g8 * inv255
        b = b8 * inv255
        y = 0.2126 * r + 0.7152 * g + 0.0722 * b
        bin_idx = int(y * 1023.0 + 0.5)
        if bin_idx < 0:
            bin_idx = 0
        elif bin_idx > 1023:
            bin_idx = 1023
        hist[bin_idx] += 1
        if y > BLOWN_LUMA:
            blown += 1
        if y < CRUSHED_LUMA:
            crushed += 1
        mx = r if r >= g and r >= b else (g if g >= b else b)
        mn = r if r <= g and r <= b else (g if g <= b else b)
        if mx > 0.0:
            sat_sum += (mx - mn) / mx
        rg = r8 - g8
        yb = 0.5 * (r8 + g8) - b8
        rg_sum += rg
        yb_sum += yb
        rg_sq += rg * rg
        yb_sq += yb * yb

    luma_sum = 0.0
    for i, count in enumerate(hist):
        luma_sum += (i / 1023.0) * count
    luma_mean = luma_sum / n_px if n_px else 0.0
    luma_median = percentile_from_hist(hist, n_px, 0.5)
    p5 = percentile_from_hist(hist, n_px, 0.05)
    p95 = percentile_from_hist(hist, n_px, 0.95)

    mean_rg = rg_sum / n_px
    mean_yb = yb_sum / n_px
    var_rg = max(rg_sq / n_px - mean_rg * mean_rg, 0.0)
    var_yb = max(yb_sq / n_px - mean_yb * mean_yb, 0.0)
    colourfulness = math.sqrt(var_rg + var_yb) + 0.3 * math.sqrt(
        mean_rg * mean_rg + mean_yb * mean_yb
    )

    tiling = tiling_metrics(rgb, width, height)

    return {
        "file": path.name,
        "width": width,
        "height": height,
        "megapixels": round(n_px / 1e6, 2),
        "luma_mean": round(luma_mean, 4),
        "luma_median": round(luma_median, 4),
        "blown_pct": round(100.0 * blown / n_px, 4),
        "crushed_pct": round(100.0 * crushed / n_px, 4),
        "p5": round(p5, 4),
        "p95": round(p95, 4),
        "dynamic_range": round(p95 - p5, 4),
        "saturation_mean": round(sat_sum / n_px, 4),
        "colourfulness": round(colourfulness, 2),
        **tiling,
    }


# --- Pure-Python 2D FFT tiling score ----------------------------------------

def _fft(values: list[complex]) -> list[complex]:
    """Iterative radix-2 Cooley-Tukey FFT. len(values) must be a power of two."""
    n = len(values)
    # bit-reversal permutation
    j = 0
    out = list(values)
    for i in range(1, n):
        bit = n >> 1
        while j & bit:
            j ^= bit
            bit >>= 1
        j |= bit
        if i < j:
            out[i], out[j] = out[j], out[i]
    length = 2
    while length <= n:
        ang = -2.0 * math.pi / length
        wlen = cmath.exp(complex(0.0, ang))
        half = length >> 1
        for i in range(0, n, length):
            w = complex(1.0, 0.0)
            for k in range(half):
                u = out[i + k]
                v = out[i + k + half] * w
                out[i + k] = u + v
                out[i + k + half] = u - v
                w *= wlen
        length <<= 1
    return out


def _fft2d(grid: list[list[float]]) -> list[list[complex]]:
    n = len(grid)
    rows = [_fft([complex(v, 0.0) for v in row]) for row in grid]
    cols = [[rows[r][c] for r in range(n)] for c in range(n)]
    cols_f = [_fft(col) for col in cols]
    # transpose back
    return [[cols_f[c][r] for c in range(n)] for r in range(n)]


def _autocorr_tiling_score(gray: list[int], n: int) -> float:
    """Fallback proxy: peak normalised autocorrelation at lags 8..n/2."""
    mean = sum(gray) / len(gray)
    centred = [v - mean for v in gray]
    energy = sum(v * v for v in centred)
    if energy <= 0.0:
        return 0.0
    best = 0.0
    for lag in range(8, n // 2 + 1, 4):
        acc = 0.0
        count = 0
        for y in range(0, n, 2):
            row = y * n
            for x in range(0, n - lag, 2):
                acc += centred[row + x] * centred[row + x + lag]
                count += 1
        if count:
            best = max(best, abs(acc / (energy * count / (n * n))))
    return best


def tiling_metrics(rgb: Image.Image, width: int, height: int) -> dict:
    """FFT peak ratio on the bottom 40% ground region (256x256 crop)."""
    top = int(height * (1.0 - TILE_REGION))
    if top >= height:
        top = max(height - 1, 0)
    region = rgb.crop((0, top, width, height)).convert("L")
    # Downsample to TILE_N x TILE_N so periodic tile grids stay representable
    # while keeping the pure-Python FFT cheap.
    region = region.resize((TILE_N, TILE_N), Image.BILINEAR)
    # High-pass: subtract a Gaussian blur so smooth lighting/height gradients
    # do not dominate the low-frequency bins; periodic grids survive.
    blurred = region.filter(ImageFilter.GaussianBlur(radius=6))
    gray = [a - b for a, b in zip(region.tobytes(), blurred.tobytes())]
    mean = sum(gray) / len(gray)
    n = TILE_N
    # Hann window (separable) after mean removal.
    hann = [0.5 - 0.5 * math.cos(2.0 * math.pi * i / (n - 1)) for i in range(n)]
    grid = []
    for y in range(n):
        wy = hann[y]
        base = y * n
        grid.append([(gray[base + x] - mean) * wy * hann[x] for x in range(n)])
    try:
        spec = _fft2d(grid)
        half = n // 2
        power = []
        total_power = 0.0
        for ky in range(n):
            sy = ky if ky <= half else ky - n
            row = spec[ky]
            for kx in range(n):
                sx = kx if kx <= half else kx - n
                if sx * sx + sy * sy < TILE_MIN_RADIUS * TILE_MIN_RADIUS:
                    continue
                p = row[kx].real * row[kx].real + row[kx].imag * row[kx].imag
                power.append((p, sx, sy))
                total_power += p
        if not power or total_power <= 0.0:
            return {
                "tiling_score": 0.0,
                "tiling_method": "fft",
                "tiling_peak_bin": [0, 0],
                "tiling_peak_period_px": None,
                "tiling_energy_top8": 0.0,
            }
        power.sort(key=lambda item: item[0], reverse=True)
        peak_p, peak_x, peak_y = power[0]
        rest = total_power - peak_p
        background = rest / max(len(power) - 1, 1)
        score = peak_p / background if background > 0.0 else 0.0
        top8 = sum(item[0] for item in power[:8])
        # Dominant period in the 256-px crop, scaled to source pixels of the
        # bottom 40% band (band height = TILE_REGION * height).
        freq = math.hypot(peak_x, peak_y)
        band_h = max(height - top, 1)
        period_crop = (n / freq) if freq > 0 else 0.0
        period_src_y = period_crop * (band_h / n)
        return {
            "tiling_score": round(score, 2),
            "tiling_method": "fft",
            "tiling_peak_bin": [peak_x, peak_y],
            "tiling_peak_period_px": round(period_src_y, 1),
            "tiling_energy_top8": round(top8 / total_power, 4),
        }
    except Exception:  # pragma: no cover - defensive fallback
        score = _autocorr_tiling_score(gray, n)
        return {
            "tiling_score": round(score * 100.0, 2),
            "tiling_method": "autocorr_fallback",
            "tiling_peak_bin": [0, 0],
            "tiling_peak_period_px": None,
            "tiling_energy_top8": None,
        }


def apply_gates(rows: list[dict], blown_gate: float, crushed_gate: float, tiling_gate: float) -> None:
    for row in rows:
        sunset = is_sunset_hero(row["file"])
        blown_ok = (row["blown_pct"] < blown_gate) if sunset else True
        crushed_ok = row["crushed_pct"] < crushed_gate
        tiling_ok = row["tiling_score"] < tiling_gate
        row["gates"] = {
            "sunset_hero": sunset,
            "blown_gate_pct": blown_gate,
            "crushed_gate_pct": crushed_gate,
            "tiling_gate": tiling_gate,
            "blown_ok": blown_ok,
            "crushed_ok": crushed_ok,
            "tiling_ok": tiling_ok,
            "pass": blown_ok and crushed_ok and tiling_ok,
        }


def format_table(rows: list[dict]) -> str:
    header = (
        f"{'file':26s} {'res':>9s} {'mean':>6s} {'med':>6s} {'blown%':>7s} "
        f"{'crush%':>7s} {'p5':>5s} {'p95':>5s} {'dyn':>5s} {'sat':>5s} "
        f"{'colorf':>7s} {'tile':>8s} {'per':>6s} {'gate':>5s}"
    )
    lines = [header, "-" * len(header)]
    for r in rows:
        res = f"{r['width']}x{r['height']}"
        period = r.get("tiling_peak_period_px")
        period_s = "-" if period is None else f"{period:.0f}"
        verdict = "PASS" if r["gates"]["pass"] else "FAIL"
        lines.append(
            f"{r['file']:26s} {res:>9s} {r['luma_mean']:6.3f} {r['luma_median']:6.3f} "
            f"{r['blown_pct']:7.3f} {r['crushed_pct']:7.3f} {r['p5']:5.3f} {r['p95']:5.3f} "
            f"{r['dynamic_range']:5.3f} {r['saturation_mean']:5.3f} {r['colourfulness']:7.1f} "
            f"{r['tiling_score']:8.2f} {period_s:>6s} {verdict:>5s}"
        )
    passed = sum(1 for r in rows if r["gates"]["pass"])
    lines.append("")
    lines.append(f"gates: {passed}/{len(rows)} images pass")
    for r in rows:
        if not r["gates"]["pass"]:
            g = r["gates"]
            fails = []
            if not g["blown_ok"]:
                fails.append(f"blown {r['blown_pct']:.3f}% >= {g['blown_gate_pct']}%")
            if not g["crushed_ok"]:
                fails.append(f"crushed {r['crushed_pct']:.3f}% >= {g['crushed_gate_pct']}%")
            if not g["tiling_ok"]:
                fails.append(f"tiling {r['tiling_score']:.2f} >= {g['tiling_gate']}")
            lines.append(f"  FAIL {r['file']}: " + "; ".join(fails))
    return "\n".join(lines)


def main(argv: list[str]) -> int:
    root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description="v0.3.1 visual gate metrics (PIL + stdlib)")
    parser.add_argument("--dir", default=str(root / "captures" / "v031"),
                        help="capture directory (default captures/v031)")
    parser.add_argument("--out", default=None,
                        help="metrics JSON path (default <dir>/metrics.json)")
    parser.add_argument("--table-out", default=None, help="optional markdown/text table output path")
    parser.add_argument("--only", default="", help="comma-separated capture basenames to include")
    parser.add_argument("--blown-gate", type=float, default=BLOWN_GATE_PCT)
    parser.add_argument("--crushed-gate", type=float, default=CRUSHED_GATE_PCT)
    parser.add_argument("--tiling-gate", type=float, default=TILING_GATE)
    parser.add_argument("--no-fail", action="store_true", help="always exit 0 (report only)")
    args = parser.parse_args(argv)

    capture_dir = Path(args.dir)
    if not capture_dir.is_dir():
        print(f"visual_gate_metrics: no such directory: {capture_dir}", file=sys.stderr)
        return 2
    only = {item.strip() for item in args.only.split(",") if item.strip()}
    files = sorted(
        p for p in capture_dir.iterdir()
        if p.is_file() and p.suffix.lower() in IMAGE_SUFFIXES
    )
    if only:
        files = [p for p in files if p.stem in only or p.name in only]
    if not files:
        print(f"visual_gate_metrics: no images found in {capture_dir}", file=sys.stderr)
        return 2

    rows = []
    for path in files:
        try:
            rows.append(image_metrics(path))
        except Exception as exc:  # unreadable/corrupt image
            print(f"visual_gate_metrics: skipped {path.name}: {exc}", file=sys.stderr)

    if not rows:
        print("visual_gate_metrics: no readable images", file=sys.stderr)
        return 2

    apply_gates(rows, args.blown_gate, args.crushed_gate, args.tiling_gate)
    table = format_table(rows)
    print(table)

    passed = sum(1 for r in rows if r["gates"]["pass"])
    doc = {
        "schema": "gtcsa/v031-visual-gate-metrics/1",
        "capture_dir": str(capture_dir),
        "gates": {
            "blown_pct_lt": args.blown_gate,
            "crushed_pct_lt": args.crushed_gate,
            "tiling_score_lt": args.tiling_gate,
            "blown_applies_to": "sunset hero shots (names without night/rain)",
            "notes": "Thresholds are look-dev hypotheses; recalibrate on the first real-GPU capture set.",
        },
        "summary": {"images": len(rows), "passed": passed, "failed": len(rows) - passed},
        "images": rows,
    }
    out_path = Path(args.out) if args.out else (capture_dir / "metrics.json")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
    print(f"\nvisual_gate_metrics: wrote {out_path}")
    if args.table_out:
        table_path = Path(args.table_out)
        table_path.parent.mkdir(parents=True, exist_ok=True)
        table_path.write_text(table + "\n", encoding="utf-8")
        print(f"visual_gate_metrics: wrote {table_path}")

    if passed != len(rows) and not args.no_fail:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
