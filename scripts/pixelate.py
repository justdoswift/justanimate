#!/usr/bin/env python3
"""把 AI 出的单物件图变成可直接用的像素 sprite。

流程：抠掉纯色背景 → 只留最大物件 → 按包围盒裁切 → 面积平均缩小 → 中值滤波 → 量化到固定色板。

用法:
    python3 scripts/pixelate.py output/42_justanimate_00002_.png --sizes 32,64
    python3 scripts/pixelate.py output/x.png --tolerance 24 --margin 2
"""
import argparse
import io
from collections import Counter
from pathlib import Path

import numpy as np
from PIL import Image, ImageChops, ImageFilter

# Endesga 32
PALETTE = [
    (190, 74, 47), (215, 118, 67), (234, 212, 170), (228, 166, 114),
    (184, 111, 80), (115, 62, 57), (62, 39, 49), (162, 38, 51),
    (228, 59, 68), (247, 118, 34), (254, 174, 52), (254, 231, 97),
    (99, 199, 77), (62, 137, 72), (38, 92, 66), (25, 60, 62),
    (18, 78, 137), (0, 153, 219), (44, 232, 245), (255, 255, 255),
    (192, 203, 220), (139, 155, 180), (90, 105, 136), (58, 68, 102),
    (38, 43, 68), (24, 20, 37), (255, 0, 68), (104, 56, 108),
    (181, 80, 136), (246, 117, 122), (232, 183, 150), (194, 133, 105),
]

# 模型常在画布四周画一圈深色画框，抠底前先切掉
FRAME_CROP = 0.03


PALETTE_ARR = np.array(PALETTE, dtype=np.int32)


def quantize(rgb: Image.Image) -> Image.Image:
    """最近邻映射到 Endesga 32。

    不用 Image.quantize(palette=...)：PIL 会把色板补齐到 256 项，多出来的黑色
    会把近黑像素吸成纯黑（不在色板里）。
    """
    arr = np.array(rgb, dtype=np.int32)
    flat = arr.reshape(-1, 3)
    uniq, inverse = np.unique(flat, axis=0, return_inverse=True)
    dist = ((uniq[:, None, :] - PALETTE_ARR[None, :, :]) ** 2).sum(axis=2)
    mapped = PALETTE_ARR[dist.argmin(axis=1)]
    return Image.fromarray(mapped[inverse].reshape(arr.shape).astype(np.uint8), "RGB")


def label_components(mask: Image.Image) -> tuple[list[int], list[list[int]]]:
    """对 L 模式 mask 做 4 连通标记。返回 (每像素 label, 每 label 的 [面积, x0, y0, x1, y1])。"""
    w, h = mask.size
    px = mask.load()
    labels = [0] * (w * h)
    stats: list[list[int]] = [[0, w, h, -1, -1]]  # 0 号是背景，占位

    for y in range(h):
        for x in range(w):
            i = y * w + x
            if labels[i] or px[x, y] == 0:
                continue
            label = len(stats)
            stats.append([0, x, y, x, y])
            labels[i] = label
            stack = [(x, y)]
            while stack:
                cx, cy = stack.pop()
                s = stats[label]
                s[0] += 1
                if cx < s[1]: s[1] = cx
                if cy < s[2]: s[2] = cy
                if cx > s[3]: s[3] = cx
                if cy > s[4]: s[4] = cy
                for nx, ny in ((cx + 1, cy), (cx - 1, cy), (cx, cy + 1), (cx, cy - 1)):
                    if 0 <= nx < w and 0 <= ny < h:
                        j = ny * w + nx
                        if not labels[j] and px[nx, ny]:
                            labels[j] = label
                            stack.append((nx, ny))
    return labels, stats


def mask_from_labels(labels: list[int], keep: set[int], size: tuple[int, int]) -> Image.Image:
    w, h = size
    out = Image.new("L", (w, h), 0)
    px = out.load()
    for y in range(h):
        row = y * w
        for x in range(w):
            if labels[row + x] in keep:
                px[x, y] = 255
    return out


def bg_mask(im: Image.Image, tolerance: int) -> Image.Image:
    """标出背景。

    背景色取全图主色（生成图常带一圈画框，取边缘颜色会取错）；
    只删面积够大的同色连通块，物件内部的白色高光不会被误挖。
    """
    w, h = im.size
    small = im.convert("RGB").resize((64, 64), Image.Resampling.NEAREST)
    dominant = Counter(small.getdata()).most_common(1)[0][0]

    diff = ImageChops.difference(im.convert("RGB"), Image.new("RGB", (w, h), dominant)).convert("L")
    near = diff.point(lambda v: 255 if v <= tolerance else 0)

    labels, stats = label_components(near)
    min_area = w * h * 0.01
    keep = {l for l in range(1, len(stats)) if stats[l][0] >= min_area}
    return mask_from_labels(labels, keep, (w, h))


def cutout(im: Image.Image, tolerance: int) -> Image.Image:
    out = im.copy()
    out.putalpha(Image.eval(bg_mask(im, tolerance), lambda v: 0 if v else 255))
    return out


def strip_panel(im: Image.Image, tolerance: int) -> Image.Image:
    """去掉物件背后的矩形底板。

    有些图会把物件画在一块纯色方板上（常有圆角）。判据：包围盒周长大部分不透明、
    且这些像素同色，说明背后有板；从这些周长像素泛洪掉该色区域。
    若该色占包围盒一半以上，说明是物件本身的底色，不动。
    """
    box = im.getchannel("A").getbbox()
    if not box:
        return im
    x0, y0, x1, y1 = box
    w, h = im.size
    px = im.load()

    perimeter = (
        [(x, y0) for x in range(x0, x1)]
        + [(x, y1 - 1) for x in range(x0, x1)]
        + [(x0, y) for y in range(y0, y1)]
        + [(x1 - 1, y) for y in range(y0, y1)]
    )
    opaque = [p for p in perimeter if px[p][3]]
    if len(opaque) < 0.6 * len(perimeter):
        return im
    base = Counter(px[p][:3] for p in opaque).most_common(1)[0][0]
    seeds = [p for p in opaque if max(abs(a - b) for a, b in zip(px[p][:3], base)) <= tolerance]
    if len(seeds) < 0.8 * len(opaque):
        return im

    seen = bytearray(w * h)
    region: list[tuple[int, int]] = []
    stack = list(seeds)
    while stack:
        x, y = stack.pop()
        i = y * w + x
        if seen[i]:
            continue
        seen[i] = 1
        c = px[x, y]
        if c[3] == 0 or max(abs(a - b) for a, b in zip(c[:3], base)) > tolerance:
            continue
        region.append((x, y))
        for nx, ny in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
            if 0 <= nx < w and 0 <= ny < h:
                stack.append((nx, ny))

    opaque_in_box = sum(1 for y in range(y0, y1) for x in range(x0, x1) if px[x, y][3])
    if not opaque_in_box or len(region) > 0.5 * opaque_in_box:
        return im
    for x, y in region:
        px[x, y] = (0, 0, 0, 0)
    return im


def keep_largest(im: Image.Image) -> tuple[Image.Image, float, int]:
    """只保留最大的连通物件，返回 (图, 纯度, 丢弃块数)。

    SDXL 常无视提示词一次出多个物件或整张网格，这里兜底：
    取面积最大的连通块，并把它包围盒内的碎块（例如分离的把手、盖子）一起保留。
    纯度 = 保留面积 / 全部前景面积，越接近 1 越像一个完整物件。
    """
    labels, stats = label_components(im.getchannel("A"))
    if len(stats) <= 1:
        return im, 1.0, 0

    biggest = max(range(1, len(stats)), key=lambda l: stats[l][0])
    _, bx0, by0, bx1, by1 = stats[biggest]
    keep = {biggest}
    for l in range(1, len(stats)):
        _, x0, y0, x1, y1 = stats[l]
        if x0 <= bx1 and x1 >= bx0 and y0 <= by1 and y1 >= by0:
            keep.add(l)  # 包围盒重叠：算作同一个物件的碎片

    total = sum(s[0] for s in stats[1:])
    purity = sum(stats[l][0] for l in keep) / total if total else 0.0
    out = im.copy()
    out.putalpha(mask_from_labels(labels, keep, im.size))
    return out, purity, len(stats) - 1 - len(keep)


def trim(im: Image.Image, margin: int = 1) -> Image.Image:
    """按不透明区域的包围盒裁切，补成正方形（保持比例、居中）。"""
    box = im.getchannel("A").getbbox()
    if box is None:
        return im
    im = im.crop(box)
    w, h = im.size
    side = max(w, h) + margin * 2
    canvas = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    canvas.paste(im, ((side - w) // 2, (side - h) // 2))
    return canvas


def metrics(im: Image.Image, purity: float, dropped: int, instances: int = 0) -> dict:
    """给候选打分的特征。整张网格/面板铺满画布，单个物件只占中间一块。"""
    a = im.getchannel("A")
    w, h = im.size
    box = a.getbbox() or (0, 0, w, h)
    bw, bh = box[2] - box[0], box[3] - box[1]
    fg = sum(a.histogram()[1:]) / (w * h)
    bbox_cov = bw * bh / (w * h)
    return {
        "purity": purity,
        "dropped": dropped,
        "instances": instances,
        "fg": fg,
        "bbox_cov": bbox_cov,
        "solidity": fg / bbox_cov if bbox_cov else 0.0,
    }


def score(m: dict) -> float:
    s = m["purity"]
    if m["bbox_cov"] > 0.9:
        s *= 0.2  # 前景铺满画布：多半是网格或面板，不是单物件
    if m["fg"] > 0.6:
        s *= 0.15  # 抠图没去掉白底或底板，剩下的是个方块，不是物件轮廓
    if m["bbox_cov"] < 0.15:
        s *= 0.6  # 物件太小，放大后细节糊
    # 物件在画布里占得越大，缩到目标尺寸时保留的细节越多
    s *= 0.7 + 0.3 * min(m["bbox_cov"] / 0.35, 1.0)
    return s


def vision_mask(im: Image.Image) -> tuple[Image.Image, int] | None:
    """用 macOS Vision 做前景分割，返回 (alpha, 实例数)。

    比按颜色抠底可靠得多：阴影、底板、渐变背景都能干净去掉。
    非 macOS 或没装 pyobjc 时返回 None，调用方回退到颜色抠图。
    """
    try:
        import numpy as np
        import Quartz
        import Vision
    except ImportError:
        return None

    buf = io.BytesIO()
    im.convert("RGB").save(buf, "PNG")
    data = buf.getvalue()
    cfdata = Quartz.CFDataCreate(None, data, len(data))
    source = Quartz.CGImageSourceCreateWithData(cfdata, None)
    cg = Quartz.CGImageSourceCreateImageAtIndex(source, 0, None)

    req = Vision.VNGenerateForegroundInstanceMaskRequest.alloc().init()
    handler = Vision.VNImageRequestHandler.alloc().initWithCGImage_options_(cg, None)
    ok, _ = handler.performRequests_error_([req], None)
    if not ok or not req.results():
        return None
    obs = req.results()[0]
    instances = obs.allInstances()
    pb, _ = obs.generateScaledMaskForImageForInstances_fromRequestHandler_error_(instances, handler, None)
    if pb is None:
        return None

    Quartz.CVPixelBufferLockBaseAddress(pb, 0)
    w = Quartz.CVPixelBufferGetWidth(pb)
    h = Quartz.CVPixelBufferGetHeight(pb)
    bpr = Quartz.CVPixelBufferGetBytesPerRow(pb)
    raw = Quartz.CVPixelBufferGetBaseAddress(pb).as_buffer(bpr * h)
    if Quartz.CVPixelBufferGetPixelFormatType(pb) == 0x4C303066:  # OneComponent32Float
        arr = np.frombuffer(raw, dtype=np.float32).reshape(h, bpr // 4)[:, :w]
        arr = np.clip(arr * 255.0, 0, 255).astype(np.uint8)
    else:
        arr = np.frombuffer(raw, dtype=np.uint8).reshape(h, bpr)[:, :w]
    Quartz.CVPixelBufferUnlockBaseAddress(pb, 0)

    mask = Image.fromarray(arr.copy(), "L")
    if mask.size != im.size:
        mask = mask.resize(im.size, Image.Resampling.BILINEAR)
    return mask, instances.count()


def prepare(src: Path, tolerance: int = 45, margin: int = 1) -> tuple[Image.Image, dict]:
    """裁画框 → 抠底 → 只留最大物件 → 按包围盒裁成正方形。返回 (图, 特征)。"""
    im = Image.open(src).convert("RGBA")
    w, h = im.size
    inset = int(min(w, h) * FRAME_CROP)
    if inset:
        im = im.crop((inset, inset, w - inset, h - inset))

    seg = vision_mask(im)
    if seg is not None and sum(seg[0].histogram()[1:]) > 0.03 * im.size[0] * im.size[1]:
        alpha, instances = seg
        cut = im.copy()
        cut.putalpha(alpha.point(lambda v: 255 if v >= 128 else 0))
        kept, purity, dropped = keep_largest(cut)
        return trim(kept, margin), metrics(cut, purity, dropped, instances)

    cut = cutout(im, tolerance)
    cut = strip_panel(cut, tolerance)
    kept, purity, dropped = keep_largest(cut)
    return trim(kept, margin), metrics(cut, purity, dropped, 0)


def to_sprite(im: Image.Image, size: int) -> Image.Image:
    small = im.resize((size, size), Image.Resampling.BOX)
    # 中值滤波压掉缩小后残留的零散杂色，边缘再由量化收拢
    rgb = small.convert("RGB").filter(ImageFilter.MedianFilter(3))
    alpha = small.getchannel("A").point(lambda v: 255 if v >= 128 else 0)
    out = quantize(rgb).convert("RGBA")
    out.putalpha(alpha)
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("--sizes", default="64", help="逗号分隔，例如 32,64")
    ap.add_argument("--tolerance", type=int, default=45, help="背景色容差")
    ap.add_argument("--margin", type=int, default=1, help="包围盒四周留白（源图像素）")
    args = ap.parse_args()

    src = Path(args.src)
    im, m = prepare(src, args.tolerance, args.margin)
    print(f"  purity {m['purity']:.2f} instances {m['instances']} score {score(m):.2f}")

    for size in (int(s) for s in args.sizes.split(",")):
        out = to_sprite(im, size)
        dst = src.with_name(f"{src.stem}_{size}.png")
        out.save(dst)
        print(dst)


if __name__ == "__main__":
    main()
