//! 动效：从一张静止 sprite 生成循环帧。
//!
//! 扩散模型出多帧之间的一致性靠不住，所以这里不走「再生成一次」，
//! 而是在同一张图上做确定性的形变——正好覆盖 idle 游戏最常见的三种动效。

use image::{Rgba, RgbaImage};

/// 循环帧数
pub const DEFAULT_FRAMES: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// 上下浮动，角色待机用
    Bob,
    /// 呼吸缩放，拾取物/特效用
    Pulse,
    /// 亮度闪烁，火光/灯光用
    Flicker,
}

impl Motion {
    pub fn as_str(self) -> &'static str {
        match self {
            Motion::Bob => "bob",
            Motion::Pulse => "pulse",
            Motion::Flicker => "flicker",
        }
    }

    pub fn parse(text: &str) -> Option<Motion> {
        match text.trim().to_ascii_lowercase().as_str() {
            "bob" => Some(Motion::Bob),
            "pulse" => Some(Motion::Pulse),
            "flicker" => Some(Motion::Flicker),
            _ => None,
        }
    }
}

/// 生成 `frames` 帧循环动画。第 0 帧就是原图，循环接得上。
pub fn animate(sprite: &RgbaImage, motion: Motion, frames: u32) -> Vec<RgbaImage> {
    let n = frames.max(2);
    (0..n).map(|i| frame(sprite, motion, i, n)).collect()
}

fn frame(src: &RgbaImage, motion: Motion, i: u32, n: u32) -> RgbaImage {
    let phase = (i as f32 / n as f32) * std::f32::consts::TAU;
    match motion {
        Motion::Bob => {
            // 幅度跟着尺寸走：64px 浮动 2px，32px 浮动 1px
            let amplitude = (src.width() / 32).max(1) as f32;
            let dy = (-amplitude * phase.sin()).round() as i32;
            shift(src, 0, dy)
        }
        Motion::Pulse => {
            let scale = 1.0 + 0.08 * phase.sin();
            let w = (src.width() as f32 * scale).round().max(1.0) as u32;
            let h = (src.height() as f32 * scale).round().max(1.0) as u32;
            let scaled = image::imageops::resize(src, w, h, image::imageops::FilterType::Nearest);
            center_into(&scaled, src.width(), src.height())
        }
        Motion::Flicker => {
            let k = 0.8 + 0.2 * phase.cos();
            brighten(src, k)
        }
    }
}

fn shift(src: &RgbaImage, dx: i32, dy: i32) -> RgbaImage {
    let (w, h) = src.dimensions();
    let mut out = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (nx, ny) = (x + dx, y + dy);
            if (0..w as i32).contains(&nx) && (0..h as i32).contains(&ny) {
                out.put_pixel(nx as u32, ny as u32, *src.get_pixel(x as u32, y as u32));
            }
        }
    }
    out
}

fn center_into(src: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let mut out = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let ox = (w as i32 - src.width() as i32) / 2;
    let oy = (h as i32 - src.height() as i32) / 2;
    for y in 0..src.height() as i32 {
        for x in 0..src.width() as i32 {
            let (nx, ny) = (x + ox, y + oy);
            if (0..w as i32).contains(&nx) && (0..h as i32).contains(&ny) {
                out.put_pixel(nx as u32, ny as u32, *src.get_pixel(x as u32, y as u32));
            }
        }
    }
    out
}

fn brighten(src: &RgbaImage, k: f32) -> RgbaImage {
    let mut out = src.clone();
    for pixel in out.pixels_mut() {
        for c in 0..3 {
            pixel[c] = (pixel[c] as f32 * k).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 中间一块不透明方块，四周透明
    fn block(size: u32) -> RgbaImage {
        let mut img = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
        for y in size / 4..size * 3 / 4 {
            for x in size / 4..size * 3 / 4 {
                img.put_pixel(x, y, Rgba([200, 120, 60, 255]));
            }
        }
        img
    }

    fn opaque(img: &RgbaImage) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for (x, y, p) in img.enumerate_pixels() {
            if p[3] > 0 {
                out.push((x, y));
            }
        }
        out
    }

    #[test]
    fn first_frame_is_the_original_for_every_motion() {
        let src = block(64);
        for motion in [Motion::Bob, Motion::Pulse, Motion::Flicker] {
            let frames = animate(&src, motion, 4);
            assert_eq!(frames.len(), 4);
            assert_eq!(frames[0], src, "{} 的第 0 帧要等于原图", motion.as_str());
        }
    }

    #[test]
    fn bob_moves_vertically_without_changing_the_silhouette() {
        let src = block(64);
        let frames = animate(&src, Motion::Bob, 4);
        // 4 帧的正弦相位：0、-90°、180°、270° → 位移 0、-2、0、+2
        let base = opaque(&src);
        let up = opaque(&frames[1]);
        assert!(up[0].1 < base[0].1, "第 2 帧应该上移");
        let down = opaque(&frames[3]);
        assert!(down[0].1 > base[0].1, "第 4 帧应该下移");
        assert_eq!(up.len(), base.len(), "只是平移，不该丢像素");
    }

    #[test]
    fn pulse_changes_size_but_keeps_the_canvas() {
        let src = block(64);
        let frames = animate(&src, Motion::Pulse, 4);
        let base = opaque(&src).len();
        let bigger = opaque(&frames[1]).len();
        assert!(bigger > base, "第 2 帧应该变大：{bigger} vs {base}");
        for frame in &frames {
            assert_eq!(frame.dimensions(), (64, 64), "画布尺寸不能变");
        }
    }

    #[test]
    fn flicker_dims_without_touching_alpha() {
        let src = block(64);
        let frames = animate(&src, Motion::Flicker, 4);
        let dim = frames[2].get_pixel(32, 32)[0];
        assert!(dim < 200, "第 3 帧应该变暗，实际 {dim}");
        assert_eq!(frames[2].get_pixel(32, 32)[3], 255, "alpha 不该动");
    }

    #[test]
    fn motion_names_round_trip() {
        for motion in [Motion::Bob, Motion::Pulse, Motion::Flicker] {
            assert_eq!(Motion::parse(motion.as_str()), Some(motion));
        }
        assert_eq!(Motion::parse("nope"), None);
    }
}
