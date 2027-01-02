#!/usr/bin/env python3
"""v0.3.1 WS-P3D: bake the 32^3 time-of-day colour LUTs.

Outputs (deterministic, no randomness):
  assets/textures/lut/gtcsa_luts.png   horizontal 32-slice strip per LUT,
                                       4 LUT bands stacked vertically:
                                       1024 x 128 RGBA8 (display-encoded sRGB-ish)
  assets/textures/lut/luts.json        metadata consumed by lut.rs + tests

Layout of one LUT band (N = 32 rows, N*N = 1024 columns):
  x = slice * N + r     (slice = blue index 0..N-1, r = red index 0..N-1)
  y = band * N + g      (g = green index 0..N-1)
LUT input/output are display-encoded (gamma 2.2), matching the LDR buffer the
post grade shader runs on. Every look applies the pinned saturation 0.94
(`GRADE_SATURATION`) inside the LUT, so the LUT replaces the parametric grade
1:1 when `LutParams::strength == 1`.

Run:  py -3 tools/bake_luts.py
"""
from __future__ import annotations

import json
import math
import os
import sys

try:
    from PIL import Image
except ImportError:  # pragma: no cover
    print("PIL (Pillow) is required: py -3 -m pip install pillow", file=sys.stderr)
    raise

N = 32
GAMMA = 2.2
# Pinned desaturation shared by every preset (see post.rs GRADE_SATURATION).
GRADE_SATURATION = 0.94

# Ordered so lut_index matches lut.rs / lut_index_for_hour():
# 0 = day, 1 = sunset, 2 = night, 3 = rain.
LOOKS = [
    {
        "name": "day",
        "contrast_punch": 0.16,
        "split": 0.30,
        "shadow_tint": (0.950, 0.995, 1.030),
        "highlight_tint": (1.030, 1.000, 0.960),
        "teal_orange": 0.12,
        "toe_curve": 0.04,
        "gain": (1.000, 1.000, 1.000),
        "lift": 0.004,
        "hi_desat": 0.15,
    },
    {
        "name": "sunset",
        "contrast_punch": 0.38,
        "split": 0.52,
        "shadow_tint": (0.930, 0.980, 1.080),
        "highlight_tint": (1.090, 1.010, 0.920),
        "teal_orange": 0.28,
        "toe_curve": 0.06,
        "gain": (1.000, 1.000, 1.000),
        "lift": 0.006,
        "hi_desat": 0.22,
    },
    {
        "name": "night",
        "contrast_punch": 0.25,
        "split": 0.38,
        "shadow_tint": (0.900, 0.970, 1.120),
        "highlight_tint": (1.040, 1.000, 1.040),
        "teal_orange": 0.10,
        "toe_curve": 0.10,
        "gain": (0.985, 0.995, 1.015),
        "lift": 0.008,
        "hi_desat": 0.18,
    },
    {
        "name": "rain",
        "contrast_punch": 0.18,
        "split": 0.45,
        "shadow_tint": (0.920, 1.000, 1.060),
        "highlight_tint": (1.020, 1.020, 0.970),
        "teal_orange": 0.16,
        "toe_curve": 0.12,
        "gain": (0.975, 1.000, 1.025),
        "lift": 0.012,
        "hi_desat": 0.26,
    },
]


def luma(c):
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]


def smoothstep(e0, e1, x):
    if e1 <= e0:
        return 0.0 if x < e0 else 1.0
    t = max(0.0, min(1.0, (x - e0) / (e1 - e0)))
    return t * t * (3.0 - 2.0 * t)


def mix(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))


def mul(a, b):
    return tuple(a[i] * b[i] for i in range(3))


def s_curve(c):
    return tuple(smoothstep(0.0, 1.0, v) for v in c)


def soft_shoulder(c, knee=0.86):
    span = 1.0 - knee
    out = []
    for v in c:
        if v > knee:
            out.append(knee + span * (1.0 - math.exp(-(v - knee) / span)))
        else:
            out.append(v)
    return tuple(out)


def linear_balance(c, amount):
    """Subtle linear-light teal-shadow / orange-highlight split."""
    if amount <= 0.0:
        return c
    lin = tuple(max(v, 0.0) ** GAMMA for v in c)
    l = luma(lin)
    l = max(0.0, min(1.0, l))
    shadow_w = (1.0 - l) ** 2 * amount
    highlight_w = (l ** 2) * amount
    teal = (0.90, 1.02, 1.06)
    orange = (1.06, 1.00, 0.92)
    tint = mul(
        mix((1.0, 1.0, 1.0), teal, shadow_w),
        mix((1.0, 1.0, 1.0), orange, highlight_w),
    )
    lin = mul(lin, tint)
    return tuple(max(v, 0.0) ** (1.0 / GAMMA) for v in lin)


def apply_look(rgb, p):
    c = rgb
    # 1) filmic contrast S-curve blend (smoothstep, like the shader).
    c = mix(c, s_curve(c), p["contrast_punch"])

    # 2) luma-weighted split toning: cool shadows, warm highlights.
    l = luma(c)
    shadow_w = (1.0 - smoothstep(0.02, 0.42, l)) * p["split"]
    highlight_w = smoothstep(0.45, 0.95, l) * p["split"]
    c = mul(c, mix((1.0, 1.0, 1.0), p["shadow_tint"], shadow_w))
    c = mul(c, mix((1.0, 1.0, 1.0), p["highlight_tint"], highlight_w))

    # 3) gentle linear-light teal-orange balance.
    c = linear_balance(c, p["teal_orange"])

    # 4) pinned saturation (replaces the parametric 0.94 mix).
    l = luma(c)
    c = mix((l, l, l), c, GRADE_SATURATION)

    # 5) black toe / curve deepening, then gain + lift.
    c = mix(c, s_curve(c), p["toe_curve"])
    c = mul(c, p["gain"])
    c = tuple(v + p["lift"] for v in c)

    # 6) smooth highlight desaturation toward white.
    l = luma(c)
    c = mix(c, (l, l, l), smoothstep(0.75, 1.0, l) * p["hi_desat"])

    # 7) asymptotic shoulder: never hard-clips.
    c = soft_shoulder(c)
    return tuple(max(0.0, min(1.0, v)) for v in c)


def bake_lut(p):
    """Returns N rows of N*N RGBA tuples (rows = g, cols = slice*N+r)."""
    rows = []
    for g in range(N):
        gv = g / (N - 1)
        row = []
        for b in range(N):
            bv = b / (N - 1)
            for r in range(N):
                rv = r / (N - 1)
                out = apply_look((rv, gv, bv), p)
                row.append(
                    (
                        int(round(out[0] * 255.0)),
                        int(round(out[1] * 255.0)),
                        int(round(out[2] * 255.0)),
                        255,
                    )
                )
        rows.append(row)
    return rows


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    out_dir = os.path.join(root, "assets", "textures", "lut")
    os.makedirs(out_dir, exist_ok=True)

    strip_rows = []
    for look in LOOKS:
        strip_rows.extend(bake_lut(look))

    png_name = "gtcsa_luts.png"
    png_path = os.path.join(out_dir, png_name)
    img = Image.new("RGBA", (N * N, N * len(LOOKS)))
    flat = [px for row in strip_rows for px in row]
    img.putdata(flat)
    img.save(png_path, optimize=True)

    meta = {
        "version": 1,
        "size": N,
        "count": len(LOOKS),
        "names": [look["name"] for look in LOOKS],
        "file": png_name,
        "layout": "strip_horizontal",
        "strip_width": N * N,
        "strip_height": N * len(LOOKS),
        "format": "rgba8unorm",
        "display_gamma": GAMMA,
        "saturation_pin": GRADE_SATURATION,
        "saturation_note": "GRADE_SATURATION 0.94 is baked into every LUT; "
        "lut_grade replaces the parametric saturation/contrast/split grade at strength 1.",
    }
    meta_path = os.path.join(out_dir, "luts.json")
    with open(meta_path, "w", encoding="utf-8", newline="\n") as f:
        json.dump(meta, f, indent=2)
        f.write("\n")

    print(f"wrote {png_path} ({N * N}x{N * len(LOOKS)}, {os.path.getsize(png_path)} bytes)")
    print(f"wrote {meta_path}")


if __name__ == "__main__":
    main()
