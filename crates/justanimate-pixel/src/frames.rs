//! 多帧对齐：把一组同尺寸的渲染帧落到同一张画布上。
//!
//! 每帧各自裁切居中会让动画抖；这里用「所有帧内容的并集 + 脚底中心锚点」，
//! 保证帧与帧之间只有姿势变化，没有位移和缩放变化。

use image::{Rgba, RgbaImage};

use crate::ops::{box_resize_to, median3_rgb, quantize_rgb};
use crate::palette::ENDESGA_32;

/// 一帧的内容包围盒（含端点）。
fn bbox(frame: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = frame.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    let mut any = false;
    for (x, y, p) in frame.enumerate_pixels() {
        if p[3] > 0 {
            any = true;
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    any.then_some((x0, y0, x1, y1))
}

/// 把多帧对齐到同一画布，缩到 `size` 并量化。`margin` 是成品四周留白（目标尺寸的像素）。
///
/// 锚点是「内容包围盒的底边中点」——走路的支撑脚因此不会上下漂。
pub fn align_frames(frames: &[RgbaImage], size: u32, margin: u32) -> Vec<RgbaImage> {
    if frames.is_empty() {
        return Vec::new();
    }
    let boxes: Vec<Option<(u32, u32, u32, u32)>> = frames.iter().map(bbox).collect();

    // 相对锚点的范围
    let (mut dx_min, mut dx_max) = (0i64, 0i64);
    let (mut dy_min, mut dy_max) = (0i64, 0i64);
    for b in boxes.iter().flatten() {
        let (x0, y0, x1, y1) = *b;
        let ax = ((x0 + x1 + 1) / 2) as i64;
        let ay = (y1 + 1) as i64;
        dx_min = dx_min.min(x0 as i64 - ax);
        dx_max = dx_max.max(x1 as i64 + 1 - ax);
        dy_min = dy_min.min(y0 as i64 - ay);
        dy_max = dy_max.max(y1 as i64 + 1 - ay);
    }
    let canvas_w = (dx_max - dx_min).max(1) as u32;
    let canvas_h = (dy_max - dy_min).max(1) as u32;

    // 统一缩放：并集矩形塞进 size - 2*margin
    let avail = size.saturating_sub(margin * 2).max(1) as f64;
    let scale = avail / canvas_w.max(canvas_h) as f64;
    let out_w = ((canvas_w as f64 * scale).round() as u32).max(1);
    let out_h = ((canvas_h as f64 * scale).round() as u32).max(1);

    frames
        .iter()
        .zip(&boxes)
        .map(|(frame, b)| {
            // 源空间画布：原点对应「锚点 + (dx_min, dy_min)」
            let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([0, 0, 0, 0]));
            if let Some((x0, y0, x1, y1)) = *b {
                let ax = ((x0 + x1 + 1) / 2) as i64;
                let ay = (y1 + 1) as i64;
                let ox = (x0 as i64 - (ax + dx_min)) as i64;
                let oy = (y0 as i64 - (ay + dy_min)) as i64;
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let cx = (ox + (x - x0) as i64) as u32;
                        let cy = (oy + (y - y0) as i64) as u32;
                        canvas.put_pixel(cx, cy, *frame.get_pixel(x, y));
                    }
                }
            }
            let small = box_resize_to(&canvas, out_w, out_h);
            // 居中放进 size×size
            let mut out = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
            let ox = (size - out_w) / 2;
            let oy = (size - out_h) / 2;
            for y in 0..out_h {
                for x in 0..out_w {
                    out.put_pixel(ox + x, oy + y, *small.get_pixel(x, y));
                }
            }
            finish(&out)
        })
        .collect()
}

/// 缩放之后收尾：中值滤波压噪、量化到固定色板、alpha 二值化。
pub fn finish(img: &RgbaImage) -> RgbaImage {
    let rgb = median3_rgb(img);
    let mut out = quantize_rgb(&rgb, &ENDESGA_32);
    for (i, p) in out.pixels_mut().enumerate() {
        p[3] = if img.as_raw()[i * 4 + 3] >= 128 { 255 } else { 0 };
    }
    out
}

/// 把多帧拼成一张横条图，导出时按帧切。
pub fn strip(frames: &[RgbaImage]) -> RgbaImage {
    let size = frames.first().map(|f| f.width()).unwrap_or(0);
    let mut out = RgbaImage::from_pixel(size * frames.len() as u32, size, Rgba([0, 0, 0, 0]));
    for (i, frame) in frames.iter().enumerate() {
        for y in 0..frame.height() {
            for x in 0..frame.width() {
                out.put_pixel(i as u32 * size + x, y, *frame.get_pixel(x, y));
            }
        }
    }
    out
}

/// 把横条图切回单帧——`strip` 的逆操作。
///
/// 帧宽按 `宽 / count` 均分；除不尽时右边多出的几列丢掉。
pub fn split_strip(sheet: &RgbaImage, count: u32) -> Vec<RgbaImage> {
    let (w, h) = sheet.dimensions();
    if w == 0 || h == 0 {
        return vec![sheet.clone()];
    }
    let count = count.clamp(1, w);
    let cell = w / count;
    (0..count)
        .map(|i| image::imageops::crop_imm(sheet, i * cell, 0, cell, h).to_image())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(w: u32, h: u32, cx: u32, bottom: u32, r: u32) -> RgbaImage {
        let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
        for y in bottom.saturating_sub(r)..=bottom.min(h - 1) {
            for x in cx.saturating_sub(r)..=(cx + r).min(w - 1) {
                img.put_pixel(x, y, Rgba([200, 120, 60, 255]));
            }
        }
        img
    }

    fn opaque_bbox(img: &RgbaImage) -> (u32, u32, u32, u32) {
        bbox(img).expect("应该有内容")
    }

    #[test]
    fn frames_share_one_canvas_so_they_do_not_jitter() {
        // 同一个物体在源图里左右上下移动，对齐后应该落在完全一样的位置
        let a = dot(256, 256, 100, 200, 10);
        let b = dot(256, 256, 140, 230, 10);
        let out = align_frames(&[a, b], 64, 2);
        assert_eq!(out.len(), 2);
        let (ax0, ay0, ax1, ay1) = opaque_bbox(&out[0]);
        let (bx0, by0, bx1, by1) = opaque_bbox(&out[1]);
        assert_eq!((ax0, ay0, ax1, ay1), (bx0, by0, bx1, by1), "对齐后包围盒必须一致");
        assert!(ax1 - ax0 >= 4, "64px 下物体应该够大：{}", ax1 - ax0);
    }

    #[test]
    fn a_taller_frame_sets_the_scale_for_everyone() {
        let short = dot(256, 256, 128, 240, 8); // 矮
        let tall = {
            let mut img = RgbaImage::from_pixel(256, 256, Rgba([0, 0, 0, 0]));
            for y in 60..240 {
                for x in 120..136 {
                    img.put_pixel(x, y, Rgba([200, 120, 60, 255]));
                }
            }
            img
        };
        let out = align_frames(&[short, tall], 64, 2);
        for frame in &out {
            assert_eq!(frame.dimensions(), (64, 64));
            let (x0, y0, x1, y1) = opaque_bbox(frame);
            assert!(x1 < 64 && y1 < 64, "不能溢出画布");
            assert!(y1 - y0 <= 60, "要给留白留空间：{}", y1 - y0);
            assert!(x0 > 0 || x1 < 63 || y0 > 0, "四周应该留白");
        }
    }

    #[test]
    fn strip_lays_frames_side_by_side() {
        let src: Vec<RgbaImage> = (0..3).map(|_| dot(256, 256, 100, 200, 10)).collect();
        let frames = align_frames(&src, 32, 1);
        let s = strip(&frames);
        assert_eq!(s.dimensions(), (96, 32));
        // 每一格内容应该一致
        let cell0 = opaque_bbox(&frames[0]);
        let mut shifted = RgbaImage::from_pixel(32, 32, Rgba([0, 0, 0, 0]));
        for y in 0..32 {
            for x in 0..32 {
                shifted.put_pixel(x, y, *s.get_pixel(x + 32, y));
            }
        }
        assert_eq!(opaque_bbox(&shifted), cell0);
    }

    #[test]
    fn empty_frames_are_tolerated() {
        let empty = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 0]));
        let out = align_frames(&[dot(64, 64, 32, 60, 4), empty], 32, 1);
        assert_eq!(out.len(), 2);
        assert!(bbox(&out[1]).is_none(), "空帧对齐后仍然是空的");
    }

    #[test]
    fn split_strip_undoes_strip() {
        let src = vec![
            dot(256, 256, 100, 200, 10),
            dot(256, 256, 140, 230, 10),
            dot(256, 256, 120, 180, 6),
        ];
        let frames = align_frames(&src, 32, 1);
        let sheet = strip(&frames);
        let back = split_strip(&sheet, 3);
        assert_eq!(back.len(), 3);
        for (i, (want, got)) in frames.iter().zip(&back).enumerate() {
            assert_eq!(want.dimensions(), got.dimensions(), "第 {i} 帧尺寸");
            assert_eq!(want.as_raw(), got.as_raw(), "第 {i} 帧内容应该原样切回来");
        }
    }

    #[test]
    fn split_strip_drops_the_remainder_when_width_does_not_divide() {
        // 3 帧 10px 拼成 30px，按 4 帧切 → 每帧 7px，右边 2px 丢掉
        let frames = align_frames(&[dot(64, 64, 32, 60, 4)], 10, 0);
        let sheet = strip(&[frames[0].clone(), frames[0].clone(), frames[0].clone()]);
        let back = split_strip(&sheet, 4);
        assert_eq!(back.len(), 4);
        for frame in &back {
            assert_eq!(frame.dimensions(), (7, 10), "除不尽时按整除宽度切");
        }
    }
}
