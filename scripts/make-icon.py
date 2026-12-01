#!/usr/bin/env python3
"""生成 app 图标：把素材库里的真实 sprite 排成 atlas 网格，再套 macOS 的圆角方块。

图标就是这条流水线输出的样子——四个 64px 素材摆进图集，不是另画一张贴上去。
固定用的四张素材在 app/icons/，所以克隆下来跑一次就是同一个图标。

用法：
  .venv/bin/python scripts/make-icon.py            # 默认：app/icons/ 里第一张铺满
  .venv/bin/python scripts/make-icon.py x.png      # 换一张铺满
  .venv/bin/python scripts/make-icon.py --atlas    # 四张拼成 2×2 图集
"""

import argparse
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "app/icons"

CANVAS = 1024
# macOS 圆角方块：圆角半径约为边长的 0.18
RADIUS = 184
# 浅暖底：素材多是深色剪影，压在深色底上会糊
TOP, BOTTOM = (243, 238, 228), (223, 212, 195)
CARD = (255, 253, 249, 255)
CARD_RADIUS = 52
# 网格区留白：左右各 118，格子之间 24
INSET, GAP = 96, 20


def squircle(size: int) -> Image.Image:
    """深色圆角方块，带一点上亮下暗的渐变。"""
    grad = Image.new("RGB", (1, size), TOP)
    for y in range(size):
        t = y / max(size - 1, 1)
        grad.putpixel((0, y), tuple(round(TOP[i] + (BOTTOM[i] - TOP[i]) * t) for i in range(3)))
    grad = grad.resize((size, size))

    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, size - 1, size - 1), RADIUS, fill=255)

    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.paste(grad, (0, 0), mask)
    edge = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ImageDraw.Draw(edge).rounded_rectangle(
        (1, 1, size - 2, size - 2), RADIUS - 1, outline=(90, 74, 58, 40), width=2
    )
    out.alpha_composite(edge)
    return out


def fit(sprite: Image.Image, box: int) -> Image.Image:
    """裁到内容边界，按整数倍放大到 box 以内，保住像素的硬边。"""
    bbox = sprite.split()[3].getbbox()
    if bbox:
        sprite = sprite.crop(bbox)
    k = max(1, box // max(sprite.size))
    big = sprite.resize((sprite.width * k, sprite.height * k), Image.NEAREST)
    if max(big.size) > box:
        r = box / max(big.size)
        big = big.resize((max(1, round(big.width * r)), max(1, round(big.height * r))), Image.NEAREST)
    return big


def atlas_icon(sprites: list[Image.Image]) -> Image.Image:
    """2×2 图集：每格一张素材卡片，就是素材库面板的样子。"""
    icon = squircle(CANVAS)
    inner = CANVAS - INSET * 2
    cell = (inner - GAP) // 2
    for i, sprite in enumerate(sprites[:4]):
        x = INSET + (i % 2) * (cell + GAP)
        y = INSET + (i // 2) * (cell + GAP)

        # 卡片下面垫一层很淡的投影，米色底上才看得出是张卡片
        shadow = Image.new("RGBA", (cell, cell), (0, 0, 0, 0))
        ImageDraw.Draw(shadow).rounded_rectangle(
            (0, 6, cell - 1, cell + 5), CARD_RADIUS, fill=(120, 100, 80, 34)
        )
        icon.alpha_composite(shadow, (x, y))

        card = Image.new("RGBA", (cell, cell), (0, 0, 0, 0))
        ImageDraw.Draw(card).rounded_rectangle(
            (0, 0, cell - 1, cell - 1), CARD_RADIUS, fill=CARD
        )
        icon.alpha_composite(card, (x, y))

        big = fit(sprite, int(cell * 0.90))
        icon.alpha_composite(big, (x + (cell - big.width) // 2, y + (cell - big.height) // 2))
    return icon


def single_icon(sprite: Image.Image) -> Image.Image:
    icon = squircle(CANVAS)
    big = fit(sprite, int(CANVAS * 0.76))
    icon.alpha_composite(big, ((CANVAS - big.width) // 2, (CANVAS - big.height) // 2))
    return icon


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("sprites", nargs="*", help="要用的 sprite；默认 app/icons/ 里第一张")
    parser.add_argument("--atlas", action="store_true", help="多张拼成 2×2 图集")
    args = parser.parse_args()

    if args.sprites:
        paths = [Path(p) for p in args.sprites]
    elif args.atlas:
        paths = sorted(ICONS.glob("*.png"))
    else:
        paths = sorted(ICONS.glob("*.png"))[:1]
    if not paths:
        print(f"{ICONS} 里没有素材", file=sys.stderr)
        return 1
    sprites = [Image.open(p).convert("RGBA") for p in paths]
    icon = atlas_icon(sprites) if (args.atlas or len(sprites) > 1) else single_icon(sprites[0])

    iconset = ROOT / "app/icon.iconset"
    if iconset.exists():
        for f in iconset.iterdir():
            f.unlink()
    iconset.mkdir(parents=True, exist_ok=True)
    for size in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            name = f"icon_{size}x{size}{'@2x' if scale == 2 else ''}.png"
            icon.resize((size * scale, size * scale), Image.LANCZOS).save(iconset / name)

    icns = ROOT / "app/icon.icns"
    subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(icns)], check=True)
    for f in iconset.iterdir():
        f.unlink()
    iconset.rmdir()

    preview = ROOT / "docs/app-icon.png"
    icon.resize((512, 512), Image.LANCZOS).save(preview)
    print(f"{icns.relative_to(ROOT)}（{icns.stat().st_size // 1024} KB）")
    print(f"{preview.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
