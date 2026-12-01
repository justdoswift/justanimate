//! 像素后处理流水线：AI 出的图 → 可直接放进游戏的 sprite。
//!
//! 与 `scripts/pixelate.py` 逐步对应，便于对照验证。

mod animate;
mod frames;
mod ops;
mod palette;
mod vision;

use image::{Rgba, RgbaImage};

pub use ops::{
    FRAME_CROP, box_resize, box_resize_to, cutout, frame_crop, keep_largest, label_components,
    median3_rgb, quantize_rgb, strip_panel, trim,
};
pub use animate::{DEFAULT_FRAMES, Motion, animate};
pub use frames::{align_frames, finish, split_strip, strip};
pub use palette::ENDESGA_32;
pub use vision::vision_mask;

/// 候选打分的特征。
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    /// 保留面积 / 全部前景面积
    pub purity: f32,
    /// 被丢弃的碎块数
    pub dropped: usize,
    /// 前景占画布比例
    pub fg: f32,
    /// 包围盒占画布比例
    pub bbox_cov: f32,
    /// Vision 识别到的实例数，0 表示走了颜色抠图回退
    pub instances: usize,
}

/// 裁画框 → 抠底 → 只留最大物件 → 按包围盒裁成正方形。
pub fn prepare(img: &RgbaImage, tolerance: u8, margin: u32) -> (RgbaImage, Metrics) {
    let cropped = frame_crop(img, FRAME_CROP);
    let (w, h) = cropped.dimensions();

    if let Some((mask, instances)) = vision::vision_mask(&cropped) {
        let on = mask.iter().filter(|&&v| v > 0).count() as f32 / (w * h) as f32;
        if on > 0.03 {
            let mut cut = cropped.clone();
            for (i, p) in cut.pixels_mut().enumerate() {
                p[3] = if mask[i] >= 128 { 255 } else { 0 };
            }
            let (kept, purity, dropped) = keep_largest(&cut);
            let m = metrics(&cut, purity, dropped, instances);
            return (trim(&kept, margin), m);
        }
    }

    let cut = strip_panel(&cutout(&cropped, tolerance), tolerance);
    let (kept, purity, dropped) = keep_largest(&cut);
    let m = metrics(&cut, purity, dropped, 0);
    (trim(&kept, margin), m)
}

fn metrics(img: &RgbaImage, purity: f32, dropped: usize, instances: usize) -> Metrics {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    let mut fg = 0u64;
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y)[3] > 0 {
                any = true;
                fg += 1;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    let canvas = (w * h) as f32;
    let bbox_cov = if any {
        ((x1 - x0 + 1) * (y1 - y0 + 1)) as f32 / canvas
    } else {
        0.0
    };
    Metrics { purity, dropped, fg: fg as f32 / canvas, bbox_cov, instances }
}

/// 候选打分：纯度为主，扣掉铺满画布（网格/面板）、底板没抠掉、过小（放大后糊）的情况。
pub fn score(m: &Metrics) -> f32 {
    let mut s = m.purity;
    if m.bbox_cov > 0.9 {
        s *= 0.2;
    }
    // 前景几乎铺满画框：抠图没去掉白底或底板，剩下的是个方块，不是物件轮廓。
    // 正常单物件的前景占比在 0.25 上下，0.6 以上只可能是没抠干净。
    if m.fg > 0.6 {
        s *= 0.15;
    }
    if m.bbox_cov < 0.15 {
        s *= 0.6;
    }
    s *= 0.7 + 0.3 * (m.bbox_cov / 0.35).min(1.0);
    s
}

/// 缩到目标尺寸并量化。
pub fn to_sprite(img: &RgbaImage, size: u32) -> RgbaImage {
    let small = box_resize(img, size);
    let rgb = median3_rgb(&small);
    let mut out = quantize_rgb(&rgb, &ENDESGA_32);
    for (i, p) in out.pixels_mut().enumerate() {
        p[3] = if small.as_raw()[i * 4 + 3] >= 128 { 255 } else { 0 };
    }
    out
}

/// 透明画布，方便测试与合成。
pub fn empty(size: u32) -> RgbaImage {
    RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]))
}
