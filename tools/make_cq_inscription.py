"""Bake the seven carved glyphs. Pass MaShanZheng-Regular.ttf as argument."""
import math
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parents[1] / 'assets/maps/chongqing_cbd/textures/cq_inscription'


def bake(font_path):
    ROOT.mkdir(exist_ok=True)
    size = (256, 2048)
    mask = Image.new('L', size)
    draw = ImageDraw.Draw(mask)
    font = ImageFont.truetype(font_path, 213)
    for i, glyph in enumerate('人民解放纪念碑'):
        x0, y0, x1, y1 = font.getbbox(glyph)
        draw.text((128 - (x0 + x1) / 2, 184 + 280 * i - (y0 + y1) / 2),
                  glyph, fill=255, font=font, stroke_width=2, stroke_fill=255)
    # Dark bevels surround a slightly recessed, gilded centre.
    recess = mask.filter(ImageFilter.MaxFilter(9)).filter(ImageFilter.GaussianBlur(2))
    gilding = mask.filter(ImageFilter.GaussianBlur(0.7))
    albedo, normal, arm = [Image.new('RGB', size) for _ in range(3)]
    rng = random.Random(1949)
    for y in range(size[1]):
        for x in range(size[0]):
            p = x, y
            depth = recess.getpixel(p) / 255
            metal = gilding.getpixel(p) / 255
            grain = rng.gauss(0, 4) + 3 * math.sin(x * .09 + y * .023)
            stone = (191 + grain, 177 + grain, 151 + grain)
            gold = (250, 184, 67)
            albedo.putpixel(p, tuple(round((a * (1 - .80 * depth)) * (1 - metal) + b * metal)
                                     for a, b in zip(stone, gold)))
            dx = recess.getpixel((min(x + 1, 255), y)) - recess.getpixel((max(x - 1, 0), y))
            dy = recess.getpixel((x, min(y + 1, 2047))) - recess.getpixel((x, max(y - 1, 0)))
            normal.putpixel(p, (128 + dx, 128 + dy, 255))
            arm.putpixel(p, (round(255 - 95 * depth * (1 - metal)),
                             round(205 - 119 * metal), round(80 * metal)))
    for name, channel in zip(('albedo', 'normal', 'rough'), (albedo, normal, arm)):
        channel.save(ROOT / f'{name}.jpg', quality=95, subsampling=0)
        channel.resize((16, 128), Image.Resampling.LANCZOS).save(ROOT / f'{name}_low.jpg', quality=95)


if __name__ == '__main__':
    bake(sys.argv[1])
