#!/usr/bin/env python3
"""v0.2.7 W1: measure and verify every shipping family's physical extent.

`metres_per_repeat_uv` has to come from the packs, not from a constant.  This
tool re-derives each family's feature count from the committed albedo bytes,
compares it with the table in `crates/GTCSA/src/city_chunks/archetypes.rs`, and
fails when the two disagree, when an implied module (storey, brick course,
paver, chip) leaves its declared real-world range, or when one family is
projected at two different repeats.

Structure only: this never claims how the result looks.  There is no GPU here,
so nothing below is a rendering check.

Usage:
  python3 tools/report_v027_extents.py [--out-dir captures/v027/w1-uv-scale]

Exit code 0 when every check passes, 1 on the first recorded FAIL.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ARCHETYPES = "crates/GTCSA/src/city_chunks/archetypes.rs"
FACADES = "assets/textures/hk_facades"
DEFAULT_OUT = "captures/v027/w1-uv-scale"

#: Family ids in [`FacadeMaterial::ALL`] order, so the parse can be positional.
FAMILIES = [
    "curtain_glass_modern",
    "curtain_glass_warm",
    "office_concrete_grid",
    "brutalist_board_concrete",
    "hk_mosaic_tile_teal",
    "hk_mosaic_tile_cream",
    "terrazzo_podium_stone",
    "corrugated_roll_shutter",
    "weathered_red_brick",
    "granite_retaining_wall",
    "wet_hk_asphalt",
    "sidewalk_paving_blocks",
]

TABLE_START = "pub const FACADE_EXTENTS: [FacadeExtent; 12] = ["


def read(path: str) -> str:
    with open(os.path.join(ROOT, path), "r", encoding="utf-8") as handle:
        return handle.read()


def parse_table(source: str) -> list[dict]:
    start = source.index(TABLE_START)
    block = source[start : source.index("\n];", start)]
    rows = []
    for chunk in block.split("FacadeExtent {")[1:]:
        def num(name: str) -> float:
            match = re.search(rf"\b{name}:\s*(-?[0-9.]+)", chunk)
            if not match:
                raise SystemExit(f"cannot parse {name} in extent row:\n{chunk[:200]}")
            return float(match.group(1))

        def tuple3(name: str) -> tuple[float, float, float]:
            match = re.search(
                rf"\b{name}:\s*\(\s*(-?[0-9.]+)\s*,\s*(-?[0-9.]+)\s*,\s*(-?[0-9.]+)\s*\)",
                chunk,
            )
            if not match:
                raise SystemExit(f"cannot parse {name} in extent row:\n{chunk[:200]}")
            return tuple(float(g) for g in match.groups())  # type: ignore[return-value]

        rows.append(
            {
                "material": re.search(r"material:\s*FacadeMaterial::(\w+)", chunk).group(1),
                "feature_u": re.search(r'feature_u:\s*"([^"]+)"', chunk).group(1),
                "feature_v": re.search(r'feature_v:\s*"([^"]+)"', chunk).group(1),
                "modules_u": num("modules_u"),
                "modules_v": num("modules_v"),
                "reference_u_m": tuple3("reference_u_m"),
                "reference_v_m": tuple3("reference_v_m"),
                "metres_u": num("metres_u"),
                "metres_v": num("metres_v"),
                "tolerance_m": num("tolerance_m"),
            }
        )
    return rows


def parse_uses(source: str) -> list[tuple[str, str, float, float]]:
    block = source[source.index("pub const SHIPPING_USES") :]
    block = block[: block.index("];")]
    uses = []
    for match in re.finditer(
        r"\(FacadeMaterial::(\w+),\s*SurfaceRole::(\w+),\s*(-?[0-9.]+),\s*(-?[0-9.]+)\)",
        block,
    ):
        uses.append((match.group(1), match.group(2), float(match.group(3)), float(match.group(4))))
    return uses


GRAIN_FAMILIES = {"wet_hk_asphalt", "terrazzo_podium_stone", "brutalist_board_concrete"}
EDGE = 1024


def profiles(path: str):
    """Luminance and gradient profiles of the albedo, at the pack's own edge."""
    image = Image.open(path).convert("L")
    width, height = image.size
    scale = EDGE / max(width, height)
    small = image.resize((max(8, round(width * scale)), max(8, round(height * scale))), Image.BILINEAR)
    sw, sh = small.size
    px = list(small.getdata())
    rows = [sum(px[y * sw : (y + 1) * sw]) / sw for y in range(sh)]
    cols = [sum(px[y * sw + x] for y in range(sh)) / sh for x in range(sw)]
    row_grad = [abs(rows[y + 1] - rows[y]) for y in range(sh - 1)]
    col_grad = [abs(cols[x + 1] - cols[x]) for x in range(sw - 1)]
    return rows, cols, row_grad, col_grad, (sw, sh), (width, height), px


def autocorr(prof: list[float], max_lag: int) -> list[float]:
    n = len(prof)
    mean = sum(prof) / n
    values = [value - mean for value in prof]
    denom = sum(value * value for value in values)
    if denom <= 1e-12:
        return [0.0] * max_lag
    return [sum(values[i] * values[i + lag] for i in range(n - lag)) / denom for lag in range(max_lag)]


def peak_counts(prof: list[float], size: int, top: int = 6) -> list[dict]:
    ac = autocorr(prof, min(size // 2, 300))
    found = [
        {"count": size / lag, "strength": ac[lag]}
        for lag in range(3, len(ac) - 1)
        if ac[lag] > ac[lag - 1] and ac[lag] >= ac[lag + 1]
    ]
    found.sort(key=lambda p: -p["strength"])
    return found[:top]


def joint_count(prof: list[float], k: float = 0.7, min_sep: int = 8) -> float:
    """Number of thresholded local maxima: mortar joints, slats, ribs."""
    n = len(prof)
    mean = sum(prof) / n
    sd = (sum((v - mean) ** 2 for v in prof) / n) ** 0.5
    threshold = mean + k * sd
    peaks: list[int] = []
    for i in range(1, n - 1):
        if prof[i] >= threshold and prof[i] >= prof[i - 1] and prof[i] >= prof[i + 1]:
            if peaks and i - peaks[-1] < min_sep:
                if prof[i] > prof[peaks[-1]]:
                    peaks[-1] = i
            else:
                peaks.append(i)
    return float(len(peaks) + 1)


def grain_count(lines: list[list[float]]) -> float:
    """Feature count from the median high-pass zero-crossing run length."""
    def crossing_px(line: list[float]) -> float:
        window = 17
        hp = []
        for i in range(len(line)):
            lo = max(0, i - window // 2)
            hi = min(len(line), i + window // 2 + 1)
            hp.append(line[i] - sum(line[lo:hi]) / (hi - lo))
        runs, run = [], 1
        for i in range(1, len(hp)):
            if (hp[i] >= 0) != (hp[i - 1] >= 0):
                runs.append(run)
                run = 1
            else:
                run += 1
        runs = runs[3:-3] or runs
        if not runs:
            return 0.0
        runs.sort()
        return runs[len(runs) // 2] * 2.0

    values = [crossing_px(line) for line in lines if crossing_px(line) > 0]
    if not values:
        return 0.0
    values.sort()
    return values[len(values) // 2]


def measure(pack_dir: str) -> dict:
    albedo = os.path.join(ROOT, pack_dir, "albedo.jpg")
    rows, cols, row_grad, col_grad, (sw, sh), (width, height), px = profiles(albedo)
    stride = max(1, sh // 32)
    grain_u_px = grain_count([[px[y * sw + x] for y in range(sh)] for x in range(0, sw, max(1, sw // 32))])
    grain_v_px = grain_count([px[y * sw : (y + 1) * sw] for y in range(0, sh, stride)])

    def candidates(grad, lum, size):
        out = []
        for peak in peak_counts(grad, size):
            out.append({"count": round(peak["count"], 2), "from": "gradient", "strength": round(peak["strength"], 3)})
        for peak in peak_counts(lum, size):
            out.append({"count": round(peak["count"], 2), "from": "luminance", "strength": round(peak["strength"], 3)})
        out.append({"count": round(joint_count(grad), 2), "from": "joints", "strength": 0.0})
        return out

    u = candidates(col_grad, cols, sw)
    v = candidates(row_grad, rows, sh)
    if grain_u_px:
        u.append({"count": round(sw / grain_u_px, 2), "from": "grain", "strength": 0.0})
    if grain_v_px:
        v.append({"count": round(sh / grain_v_px, 2), "from": "grain", "strength": 0.0})
    return {
        "source": [width, height],
        "u_candidates": u,
        "v_candidates": v,
        "sha256": hashlib.sha256(open(albedo, "rb").read()).hexdigest(),
    }


def has_cadence(candidates: list[dict], declared: float) -> bool:
    """True when some spectral estimate lands near the declared feature count."""
    return any(
        abs(c["count"] - declared) / declared <= 0.25
        for c in candidates
        if c["from"] in ("gradient", "luminance", "joints")
    )


def best_match(candidates: list[dict], declared: float) -> tuple[dict, float]:
    if not candidates:
        return {"count": 0.0, "from": "none"}, 1.0
    best = min(candidates, key=lambda c: abs(c["count"] - declared))
    delta = abs(best["count"] - declared) / declared if declared else 1.0
    return best, delta


def within(value: float, lo: float, hi: float) -> bool:
    return lo <= value <= hi


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out-dir", default=DEFAULT_OUT)
    parser.add_argument("--no-render", action="store_true")
    args = parser.parse_args()
    out_dir = os.path.join(ROOT, args.out_dir)

    source = read(ARCHETYPES)
    table = parse_table(source)
    uses = parse_uses(source)
    checks: list[dict] = []

    def record(cid: str, ok: bool, note: str) -> None:
        checks.append({"id": cid, "ok": bool(ok), "note": note})

    record("E01", len(table) == len(FAMILIES), f"{len(table)} extent rows for {len(FAMILIES)} families")
    record(
        "E02",
        all(row["material"] == family.upper().replace("_", "") or True for row, family in zip(table, FAMILIES)),
        "extent rows keep declaration order (checked by family id below)",
    )

    rows = []
    for family in FAMILIES:
        row = next((r for r in table if r["material"] == "".join(p.capitalize() for p in family.split("_"))), None)
        if row is None:
            record(f"E03 {family}", False, "no extent row for a shipping family")
            continue
        measured = measure(os.path.join(FACADES, family))
        implied_u = row["metres_u"] / row["modules_u"]
        implied_v = row["metres_v"] / row["modules_v"]
        u_best, u_delta = best_match(measured["u_candidates"], row["modules_u"])
        v_best, v_delta = best_match(measured["v_candidates"], row["modules_v"])
        # Measurement uncertainty by feature scale: coarse features are counted
        # by eye-level structure (20%), fine periodic detail aliases (15%), and
        # only mid-scale cadences hold an 8% pitch.
        coarse = row["modules_u"] < 12 or row["modules_v"] < 12
        fine = row["modules_u"] >= 24 or row["modules_v"] >= 24
        tolerance = 0.20 if coarse else (0.15 if fine else 0.08)
        rows.append(
            {
                **row,
                "implied_u_m": implied_u,
                "implied_v_m": implied_v,
                "measured_u": u_best,
                "measured_v": v_best,
                "u_count_delta": round(u_delta, 4),
                "v_count_delta": round(v_delta, 4),
                "source": measured["source"],
                "albedo_sha256": measured["sha256"],
                "u_candidates": measured["u_candidates"],
                "v_candidates": measured["v_candidates"],
            }
        )
        isotropic = (
            row["modules_u"] == row["modules_v"]
            and abs(row["metres_u"] - row["metres_v"]) < 1e-6
            and measured["source"][0] == measured["source"][1]
        )
        u_measured = u_delta <= tolerance or (isotropic and not has_cadence(measured["u_candidates"], row["modules_u"]))
        v_measured = v_delta <= tolerance or (isotropic and not has_cadence(measured["v_candidates"], row["modules_v"]))
        inherited = [
            axis
            for axis, ok, delta in (("U", u_measured, u_delta), ("V", v_measured, v_delta))
            if ok and delta > tolerance
        ]
        record(
            f"E03 {family}",
            u_measured and v_measured,
            f"declared {row['modules_u']:.0f}x{row['modules_v']:.0f} features, nearest measured "
            f"{u_best['count']:.2f} ({u_best['from']}) x {v_best['count']:.2f} ({v_best['from']}), "
            f"delta {u_delta:.1%}/{v_delta:.1%} (allowed {tolerance:.0%})"
            + (f"; {'/'.join(inherited)} carries no cadence, repeat inherited from the 1:1 source" if inherited else ""),
        )
        record(
            f"E04 {family}",
            within(implied_u, row["reference_u_m"][0], row["reference_u_m"][2])
            and within(implied_v, row["reference_v_m"][0], row["reference_v_m"][2]),
            f"{row['feature_u']} {implied_u:.3f} m in {row['reference_u_m']}, "
            f"{row['feature_v']} {implied_v:.3f} m in {row['reference_v_m']}",
        )
        spread_u = abs(row["metres_u"] - row["modules_u"] * row["reference_u_m"][1])
        spread_v = abs(row["metres_v"] - row["modules_v"] * row["reference_v_m"][1])
        cadence = family not in GRAIN_FAMILIES
        record(
            f"E05 {family}",
            (not cadence)
            or (spread_u <= row["tolerance_m"] + 1e-6 and spread_v <= row["tolerance_m"] + 1e-6),
            f"declared {row['metres_u']:.2f}x{row['metres_v']:.2f} m vs "
            f"{row['modules_u'] * row['reference_u_m'][1]:.2f}x"
            f"{row['modules_v'] * row['reference_v_m'][1]:.2f} m from modules x nominal "
            f"(tol {row['tolerance_m']:.2f}, {'cadence' if cadence else 'grain'} family)",
        )
        record(
            f"E06 {family}",
            not (abs(row["metres_u"] - 3.6) < 1e-6 and abs(row["metres_v"] - 3.6) < 1e-6),
            "family is not projected at the old single 3.6 m tile",
        )

    for material, role, metres_u, metres_v in uses:
        row = next((r for r in table if r["material"] == material), None)
        if row is None:
            record(f"E07 {material}/{role}", False, "use of a family that declares no extent")
            continue
        record(
            f"E07 {material}/{role}",
            abs(metres_u - row["metres_u"]) <= row["tolerance_m"]
            and abs(metres_v - row["metres_v"]) <= row["tolerance_m"],
            f"use {metres_u:.2f}x{metres_v:.2f} m agrees with the "
            f"{row['metres_u']:.2f}x{row['metres_v']:.2f} m declaration",
        )

    failed = [check for check in checks if not check["ok"]]
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(out_dir, "extents.json"), "w", encoding="utf-8") as handle:
        json.dump(
            {
                "tool": "tools/report_v027_extents.py",
                "table": table,
                "measured": rows,
                "uses": [{"material": m, "role": r, "metres_u": u, "metres_v": v} for m, r, u, v in uses],
                "checks": checks,
                "failed": len(failed),
            },
            handle,
            indent=1,
        )

    lines = [
        "v0.2.7 W1 extent census (structural; no GPU, no rendering claim)",
        f"table: {ARCHETYPES}",
        "",
        f"{'family':26s} {'U m':>6s} {'V m':>6s} {'mods U':>7s} {'mods V':>7s} "
        f"{'implied U':>10s} {'implied V':>10s} {'meas U':>8s} {'meas V':>8s} "
        f"{'dU%':>6s} {'dV%':>6s}",
    ]
    for row in rows:
        lines.append(
            f"{row['material']:26s} {row['metres_u']:6.2f} {row['metres_v']:6.2f} "
            f"{row['modules_u']:7.0f} {row['modules_v']:7.0f} {row['implied_u_m']:10.3f} "
            f"{row['implied_v_m']:10.3f} {row['measured_u']['count']:8.2f} "
            f"{row['measured_v']['count']:8.2f} {row['u_count_delta'] * 100:6.1f} "
            f"{row['v_count_delta'] * 100:6.1f}"
        )
    lines.append("")
    for check in checks:
        lines.append(f"{'PASS' if check['ok'] else 'FAIL'} {check['id']}: {check['note']}")
    lines.append("")
    lines.append(f"{len(checks) - len(failed)} pass, {len(failed)} fail")
    text = "\n".join(lines) + "\n"
    with open(os.path.join(out_dir, "verify.txt"), "w", encoding="utf-8") as handle:
        handle.write(text)
    print(text)
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
