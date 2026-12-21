"""Bake the Jiefangbei podium's normal, ARM and light masks with Pillow."""
from math import floor, sin, tau
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1] / "assets/maps/chongqing_cbd/textures"
SIZE = 512


def glass(u, v):
    # Eight windows across, four floors high, with a cap over each floor.
    x, y = (8 * u) % 1, (4 * v) % 1
    if min(y, 1 - y) < .066:
        return (128, 128, 255), (232, 112, 153)
    if min(x, 1 - x) < .019 or min(y, 1 - y) < .078:
        return (128, 128, 255), (128, 173, 8)
    # Slight bow and a different installation angle per pane.
    phase = floor(8 * u) * 17 + floor(4 * v) * 7
    nx = 128 + round(4 * sin(tau * x) + 2 * sin(phase))
    ny = 128 + round(3 * sin(tau * y) + 2 * sin(phase + 2))
    return (nx, ny, 255), (248, 52 + phase % 19, 78)


def storefront(u, v):
    x, y = (2 * u) % 1, (2 * v) % 1
    if y < .27:
        return (128, 128, 255), (246, 137, 48)
    if min(abs(x - edge) for edge in (.015, .34, .66, .985)) < .01:
        return (128, 128, 255), (186, 87, 179)
    return (128 + round(3 * sin(3 * tau * x)), 128, 255), (242, 65, 42)


def bake(name, sample):
    root = ROOT / name
    normal = Image.new("RGB", (SIZE, SIZE))
    arm = Image.new("RGB", normal.size)
    for y in range(SIZE):
        for x in range(SIZE):
            n, a = sample((x + .5) / SIZE, (y + .5) / SIZE)
            normal.putpixel((x, y), n)
            arm.putpixel((x, y), a)
    for stem, channel in (("normal", normal), ("rough", arm)):
        channel.save(root / f"{stem}.jpg", quality=95, subsampling=0)
        channel.resize((128, 128), Image.Resampling.LANCZOS).save(
            root / f"{stem}_low.jpg", quality=95, subsampling=0
        )


if __name__ == "__main__":
    bake("cq_retail_glass", glass)
    bake("cq_retail", storefront)
    shops = ROOT / "cq_retail"
    with Image.open(shops / "albedo.jpg") as atlas:
        light = atlas.convert("L").point(lambda luma: max(0, (luma - 162) * 3))
        dark = Image.new("L", light.size)
        Image.merge("RGBA", (dark, dark, light, Image.new("L", light.size, 255))).save(
            shops / "surface_mask.png"
        )
