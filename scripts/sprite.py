#!/usr/bin/env python3
"""一条命令产出可用 sprite：出 N 个候选 → 打分 → 取最像单物件的一张。

用法:
    python3 scripts/sprite.py "a rusty water can"
    python3 scripts/sprite.py "a battered gas mask" --count 6 --sizes 32,64 --seed 7
    python3 scripts/sprite.py "a wooden crate" --count 4 --pick 2   # 人工指定候选

产物:
    output/sprites/<slug>_<size>.png          最终 sprite（透明底）
    output/sprites/<slug>_candidates.png      候选对照图，标注分数，红框为选中项
"""
import argparse
import json
import re
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gen  # noqa: E402
import pixelate  # noqa: E402

OUT = Path(__file__).resolve().parent.parent / "output" / "sprites"


def slugify(subject: str) -> str:
    return re.sub(r"[^a-z0-9]+", "_", subject.lower()).strip("_")[:40]


def contact_sheet(candidates: list[tuple[Path, dict, float]], picked: int, dst: Path) -> None:
    cell, pad = 128, 12
    w = pad + len(candidates) * (cell + pad)
    sheet = Image.new("RGBA", (w, cell + 52), (250, 250, 250, 255))
    d = ImageDraw.Draw(sheet)
    for i, (thumb, m, s) in enumerate(candidates):
        x0 = pad + i * (cell + pad)
        sprite = Image.open(thumb).convert("RGBA").resize((cell, cell), Image.Resampling.NEAREST)
        sheet.alpha_composite(sprite, (x0, 22))
        d.text((x0 + 2, 2), f"#{i}  score {s:.2f}", fill=(0, 0, 0, 255))
        d.text((x0 + 2, 12), f"purity {m['purity']:.2f}  cov {m['bbox_cov']:.2f}", fill=(90, 90, 90, 255))
        if i == picked:
            d.rectangle([x0 - 2, 20, x0 + cell + 1, 22 + cell + 1], outline=(220, 60, 40, 255), width=2)
            d.text((x0 + 2, cell + 30), "picked", fill=(220, 60, 40, 255))
    sheet.convert("RGB").save(dst)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("subject")
    ap.add_argument("--count", type=int, default=4, help="候选张数")
    ap.add_argument("--sizes", default="64")
    ap.add_argument("--seed", type=int, default=42)
    ap.add_argument("--size", type=int, default=512, help="生成分辨率")
    ap.add_argument("--pick", type=int, default=None, help="人工指定候选编号，跳过自动打分")
    ap.add_argument("--reuse", action="store_true", help="复用上次生成的候选图，只重跑后处理")
    args = ap.parse_args()

    OUT.mkdir(parents=True, exist_ok=True)
    slug = slugify(args.subject)
    sizes = [int(s) for s in args.sizes.split(",")]

    manifest = OUT / f"{slug}_raw.json"
    if args.reuse and manifest.exists():
        raw = [Path(p) for p in json.loads(manifest.read_text())]
        print(f"reusing {len(raw)} candidate(s) from {manifest.name}")
    else:
        raw = gen.generate(args.subject, args.seed, args.size, args.count)
        manifest.write_text(json.dumps([str(p) for p in raw], indent=2))

    scored: list[tuple[Path, dict, float, Image.Image]] = []
    for path in raw:
        im, m = pixelate.prepare(path)
        scored.append((path, m, pixelate.score(m), im))
        print(
            f"  {path.name}  purity {m['purity']:.2f}  cov {m['bbox_cov']:.2f}  "
            f"inst {m['instances']}  score {pixelate.score(m):.2f}"
        )

    picked = args.pick if args.pick is not None else max(range(len(scored)), key=lambda i: scored[i][2])
    print(f"picked #{picked}")

    for size in sizes:
        dst = OUT / f"{slug}_{size}.png"
        pixelate.to_sprite(scored[picked][3], size).save(dst)
        print(f"wrote {dst}")

    sheet = OUT / f"{slug}_candidates.png"
    with tempfile.TemporaryDirectory() as tmp:
        thumbs = []
        for i, (_, m, s, im) in enumerate(scored):
            thumb = Path(tmp) / f"{i}.png"
            pixelate.to_sprite(im, 64).save(thumb)
            thumbs.append((thumb, m, s))
        contact_sheet(thumbs, picked, sheet)
    print(f"wrote {sheet}")


if __name__ == "__main__":
    main()
