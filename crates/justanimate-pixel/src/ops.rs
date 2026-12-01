//! 纯图像运算。不碰 UI、不碰网络，全部可以脱离外部服务测试。
//!
//! 这里的实现是 `scripts/pixelate.py` 的对照版本：同样的步骤、同样的顺序。

use image::{Rgba, RgbaImage};

/// 模型常在画布四周画一圈深色画框，抠底前先切掉。
pub const FRAME_CROP: f32 = 0.03;

#[derive(Clone, Copy, Debug, Default)]
pub struct Comp {
    pub area: u32,
    /// 包围盒，含端点
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

#[derive(Debug)]
pub struct Labeling {
    /// 每像素的连通块编号，0 表示背景
    pub labels: Vec<u32>,
    /// 下标即编号；0 号是背景占位
    pub comps: Vec<Comp>,
    pub width: u32,
    pub height: u32,
}

/// 切掉四周画框。
pub fn frame_crop(img: &RgbaImage, ratio: f32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let inset = (w.min(h) as f32 * ratio) as u32;
    if inset == 0 || inset * 2 >= w.min(h) {
        return img.clone();
    }
    image::imageops::crop_imm(img, inset, inset, w - 2 * inset, h - 2 * inset).to_image()
}

/// 4 连通标记。
pub fn label_components(mask: &[bool], width: u32, height: u32) -> Labeling {
    let mut labels = vec![0u32; (width * height) as usize];
    let mut comps = vec![Comp::default()];
    let mut stack: Vec<(u32, u32)> = Vec::new();

    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) as usize;
            if labels[i] != 0 || !mask[i] {
                continue;
            }
            let id = comps.len() as u32;
            comps.push(Comp { area: 0, x0: x, y0: y, x1: x, y1: y });
            labels[i] = id;
            stack.push((x, y));

            while let Some((cx, cy)) = stack.pop() {
                let c = &mut comps[id as usize];
                c.area += 1;
                c.x0 = c.x0.min(cx);
                c.y0 = c.y0.min(cy);
                c.x1 = c.x1.max(cx);
                c.y1 = c.y1.max(cy);

                let visit = |nx: u32, ny: u32, labels: &mut Vec<u32>, stack: &mut Vec<(u32, u32)>| {
                    let j = (ny * width + nx) as usize;
                    if labels[j] == 0 && mask[j] {
                        labels[j] = id;
                        stack.push((nx, ny));
                    }
                };
                if cx + 1 < width {
                    visit(cx + 1, cy, &mut labels, &mut stack);
                }
                if cx > 0 {
                    visit(cx - 1, cy, &mut labels, &mut stack);
                }
                if cy + 1 < height {
                    visit(cx, cy + 1, &mut labels, &mut stack);
                }
                if cy > 0 {
                    visit(cx, cy - 1, &mut labels, &mut stack);
                }
            }
        }
    }

    Labeling { labels, comps, width, height }
}

/// 按 alpha 取连通块。
pub fn alpha_mask(img: &RgbaImage) -> Vec<bool> {
    img.pixels().map(|p| p[3] > 0).collect()
}

/// 只保留最大的连通物件，返回 (图, 纯度, 丢弃块数)。
///
/// 包围盒与最大块重叠的碎片算同一个物件（分离的把手、盖子），其余丢掉。
pub fn keep_largest(img: &RgbaImage) -> (RgbaImage, f32, usize) {
    let (w, h) = img.dimensions();
    let lab = label_components(&alpha_mask(img), w, h);
    if lab.comps.len() <= 1 {
        return (img.clone(), 1.0, 0);
    }

    let biggest = (1..lab.comps.len())
        .max_by_key(|&i| lab.comps[i].area)
        .expect("comps 至少有 1 个前景块");
    let b = lab.comps[biggest];

    let mut keep = vec![false; lab.comps.len()];
    keep[biggest] = true;
    for (i, c) in lab.comps.iter().enumerate().skip(1) {
        if c.x0 <= b.x1 && c.x1 >= b.x0 && c.y0 <= b.y1 && c.y1 >= b.y0 {
            keep[i] = true;
        }
    }

    let total: u64 = lab.comps[1..].iter().map(|c| c.area as u64).sum();
    let kept: u64 = (1..lab.comps.len()).filter(|&i| keep[i]).map(|i| lab.comps[i].area as u64).sum();
    let purity = if total == 0 { 0.0 } else { kept as f64 / total as f64 } as f32;
    let dropped = (1..lab.comps.len()).filter(|&i| !keep[i]).count();

    let mut out = img.clone();
    for (i, p) in out.pixels_mut().enumerate() {
        if !keep[lab.labels[i] as usize] {
            p[3] = 0;
        }
    }
    (out, purity, dropped)
}

/// 按不透明区域的包围盒裁切，补成正方形（保持比例、居中）。
pub fn trim(img: &RgbaImage, margin: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y)[3] > 0 {
                any = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if !any {
        return img.clone();
    }

    let cw = x1 - x0 + 1;
    let ch = y1 - y0 + 1;
    let side = cw.max(ch) + margin * 2;
    let mut out = RgbaImage::from_pixel(side, side, Rgba([0, 0, 0, 0]));
    let (ox, oy) = ((side - cw) / 2, (side - ch) / 2);
    for y in 0..ch {
        for x in 0..cw {
            out.put_pixel(ox + x, oy + y, *img.get_pixel(x0 + x, y0 + y));
        }
    }
    out
}

/// 面积平均缩小（Pillow `Image.Resampling.BOX` 的语义）。
///
/// 不能用 NEAREST：源图的“像素”在 512² 里每格 6–8px，硬缩等于随机抽样。
///
/// 注意 Pillow 的 BOX 不是严格的面积加权：它把支撑窗内的采样点等权（窗宽 =
/// 缩放比的倒数），所以非整数倍缩放时边界像素的权重和纯面积法不同。这里照它的
/// 语义实现，保证与 `scripts/pixelate.py` 的输出可直接对照。
pub fn box_resize(img: &RgbaImage, size: u32) -> RgbaImage {
    box_resize_to(img, size, size)
}

/// 同上，但目标宽高可以不同。
pub fn box_resize_to(img: &RgbaImage, out_w: u32, out_h: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = RgbaImage::new(out_w, out_h);
    let sx = w as f64 / out_w as f64;
    let sy = h as f64 / out_h as f64;
    let support_x = 0.5 * sx.max(1.0);
    let support_y = 0.5 * sy.max(1.0);

    for oy in 0..out_h {
        let cy = (oy as f64 + 0.5) * sy;
        let y0 = ((cy - support_y + 0.5) as i64).max(0) as u32;
        let y1 = ((cy + support_y + 0.5) as i64).min(h as i64) as u32;
        for ox in 0..out_w {
            let cx = (ox as f64 + 0.5) * sx;
            let x0 = ((cx - support_x + 0.5) as i64).max(0) as u32;
            let x1 = ((cx + support_x + 0.5) as i64).min(w as i64) as u32;

            let mut acc = [0f64; 4];
            let mut wsum = 0f64;
            for iy in y0..y1 {
                let ty = ((iy as f64 + 0.5 - cy) / sy.max(1.0)).abs();
                if ty > 0.5 {
                    continue;
                }
                for ix in x0..x1 {
                    let tx = ((ix as f64 + 0.5 - cx) / sx.max(1.0)).abs();
                    if tx > 0.5 {
                        continue;
                    }
                    let p = img.get_pixel(ix, iy);
                    let a = p[3] as f64 / 255.0;
                    // Pillow 对 RGBA 先做 alpha 预乘再重采样，这里跟着做，否则透明区的 RGB 会不同
                    acc[0] += p[0] as f64 * a;
                    acc[1] += p[1] as f64 * a;
                    acc[2] += p[2] as f64 * a;
                    acc[3] += p[3] as f64;
                    wsum += 1.0;
                }
            }

            let mut px = [0u8; 4];
            if wsum > 0.0 {
                let a_out = acc[3] / wsum;
                if a_out > 0.0 {
                    for c in 0..3 {
                        let v = acc[c] / wsum * 255.0 / a_out;
                        px[c] = (v + 0.5).clamp(0.0, 255.0) as u8;
                    }
                }
                px[3] = (a_out + 0.5).clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(ox, oy, Rgba(px));
        }
    }
    out
}

/// 3×3 中值滤波，只处理 RGB（alpha 由缩小后的 alpha 阈值决定）。
pub fn median3_rgb(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = img.clone();
    let mut buf = [0u8; 9];

    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                let mut k = 0;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let px = (x as i32 + dx).clamp(0, w as i32 - 1) as u32;
                        let py = (y as i32 + dy).clamp(0, h as i32 - 1) as u32;
                        buf[k] = img.get_pixel(px, py)[c as usize];
                        k += 1;
                    }
                }
                buf.sort_unstable();
                out.get_pixel_mut(x, y)[c] = buf[4];
            }
        }
    }
    out
}

/// 量化到固定色板（最近邻，不抖动）。
pub fn quantize_rgb(img: &RgbaImage, palette: &[[u8; 3]]) -> RgbaImage {
    let mut out = img.clone();
    let mut cache: std::collections::HashMap<[u8; 3], [u8; 3]> = std::collections::HashMap::new();

    for p in out.pixels_mut() {
        let rgb = [p[0], p[1], p[2]];
        let mapped = *cache.entry(rgb).or_insert_with(|| {
            let mut best = palette[0];
            let mut best_d = u32::MAX;
            for c in palette {
                let d = (c[0] as i32 - rgb[0] as i32).pow(2) as u32
                    + (c[1] as i32 - rgb[1] as i32).pow(2) as u32
                    + (c[2] as i32 - rgb[2] as i32).pow(2) as u32;
                if d < best_d {
                    best_d = d;
                    best = *c;
                }
            }
            best
        });
        p[0] = mapped[0];
        p[1] = mapped[1];
        p[2] = mapped[2];
    }
    out
}

/// 全图主色：先 NEAREST 缩到 64²，再取众数（与 Python 的 Counter 一致）。
pub fn dominant_color(img: &RgbaImage) -> [u8; 3] {
    let (w, h) = img.dimensions();
    let mut counts: Vec<([u8; 3], u32)> = Vec::new();
    for y in 0..64u32 {
        for x in 0..64u32 {
            let sx = (x * w / 64).min(w - 1);
            let sy = (y * h / 64).min(h - 1);
            let p = img.get_pixel(sx, sy);
            let c = [p[0], p[1], p[2]];
            match counts.iter_mut().find(|(k, _)| *k == c) {
                Some((_, n)) => *n += 1,
                None => counts.push((c, 1)),
            }
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(c, _)| c)
        .unwrap_or([255, 255, 255])
}

/// 背景掩码：与主色接近、且面积够大的连通块。
///
/// 只删大块，物件内部的同色高光不会被误挖。
pub fn bg_mask(img: &RgbaImage, tolerance: u8) -> Vec<bool> {
    let (w, h) = img.dimensions();
    let base = dominant_color(img);
    let near: Vec<bool> = img
        .pixels()
        .map(|p| {
            (0..3).all(|c| (p[c] as i32 - base[c] as i32).unsigned_abs() <= tolerance as u32)
        })
        .collect();

    let lab = label_components(&near, w, h);
    let min_area = (w * h) as f32 * 0.01;
    let mut mask = vec![false; near.len()];
    for (i, l) in lab.labels.iter().enumerate() {
        if *l != 0 && (lab.comps[*l as usize].area as f32) >= min_area {
            mask[i] = true;
        }
    }
    mask
}

/// 按背景掩码抠底。
pub fn cutout(img: &RgbaImage, tolerance: u8) -> RgbaImage {
    let mask = bg_mask(img, tolerance);
    let mut out = img.clone();
    for (i, p) in out.pixels_mut().enumerate() {
        if mask[i] {
            p[3] = 0;
        }
    }
    out
}

/// 去掉物件背后的矩形底板。
///
/// 判据：包围盒周长大部分不透明且同色。该色占包围盒一半以上时判定为物件底色，不动。
pub fn strip_panel(img: &RgbaImage, tolerance: u8) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y)[3] > 0 {
                any = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if !any {
        return img.clone();
    }
    let (x1, y1) = (x1 + 1, y1 + 1); // 转成不含端点的上界，便于取周长

    let mut perimeter: Vec<(u32, u32)> = Vec::new();
    for x in x0..x1 {
        perimeter.push((x, y0));
        perimeter.push((x, y1 - 1));
    }
    for y in y0..y1 {
        perimeter.push((x0, y));
        perimeter.push((x1 - 1, y));
    }

    let opaque: Vec<(u32, u32)> = perimeter
        .iter()
        .copied()
        .filter(|p| img.get_pixel(p.0, p.1)[3] > 0)
        .collect();
    if (opaque.len() as f32) < 0.6 * perimeter.len() as f32 {
        return img.clone();
    }

    let mut counts: Vec<([u8; 3], u32)> = Vec::new();
    for p in &opaque {
        let px = img.get_pixel(p.0, p.1);
        let c = [px[0], px[1], px[2]];
        match counts.iter_mut().find(|(k, _)| *k == c) {
            Some((_, n)) => *n += 1,
            None => counts.push((c, 1)),
        }
    }
    let base = counts.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c).unwrap_or([0, 0, 0]);

    let close = |p: &(u32, u32)| -> bool {
        let px = img.get_pixel(p.0, p.1);
        (0..3).all(|c| (px[c] as i32 - base[c] as i32).unsigned_abs() <= tolerance as u32)
    };
    let seeds: Vec<(u32, u32)> = opaque.iter().copied().filter(close).collect();
    if (seeds.len() as f32) < 0.8 * opaque.len() as f32 {
        return img.clone();
    }

    let mut seen = vec![false; (w * h) as usize];
    let mut region: Vec<(u32, u32)> = Vec::new();
    let mut stack = seeds;
    while let Some((x, y)) = stack.pop() {
        let i = (y * w + x) as usize;
        if seen[i] {
            continue;
        }
        seen[i] = true;
        if img.get_pixel(x, y)[3] == 0 || !close(&(x, y)) {
            continue;
        }
        region.push((x, y));
        if x + 1 < w {
            stack.push((x + 1, y));
        }
        if x > 0 {
            stack.push((x - 1, y));
        }
        if y + 1 < h {
            stack.push((x, y + 1));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
    }

    let opaque_in_box: u32 = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| img.get_pixel(x, y)[3] > 0)
        .count() as u32;
    if opaque_in_box == 0 || (region.len() as f32) > 0.5 * opaque_in_box as f32 {
        return img.clone();
    }

    let mut out = img.clone();
    for (x, y) in region {
        out.get_pixel_mut(x, y)[3] = 0;
    }
    out
}
