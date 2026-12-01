//! 流水线行为测试。期望值取自 Pillow 的实测结果，而不是本实现自己的输出。

use image::{Rgba, RgbaImage};
use justanimate_pixel as pixel;

fn rgba(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]))
}

fn rows(values: &[u8]) -> RgbaImage {
    // 5×5，每行都是给定的 5 个灰度值，alpha 全不透明
    let mut img = rgba(5, 5);
    for y in 0..5 {
        for (x, v) in values.iter().enumerate() {
            img.put_pixel(x as u32, y, Rgba([*v, *v, *v, 255]));
        }
    }
    img
}

#[test]
fn box_resize_uses_pillow_support_window_not_area_weighting() {
    // Pillow 的 BOX 把支撑窗内的采样点等权；纯面积加权会得到 [0, 0, 153]。
    let out = pixel::box_resize(&rows(&[0, 0, 0, 0, 255]), 3);
    let got: Vec<u8> = (0..3).map(|x| out.get_pixel(x, 0)[0]).collect();
    assert_eq!(got, vec![0, 0, 128]);
}

#[test]
fn box_resize_premultiplies_alpha() {
    // 一个不透明红点 + 三个全透明黑点：预乘后仍是纯红，不预乘会被拉成暗红
    let mut img = rgba(2, 2);
    img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    let out = pixel::box_resize(&img, 1);
    let p = out.get_pixel(0, 0);
    assert_eq!(p[3], 64, "alpha 应该是 255/4 四舍五入");
    assert_eq!([p[0], p[1], p[2]], [255, 0, 0], "颜色不该被透明像素稀释");
}

#[test]
fn median3_matches_pillow_edge_replication() {
    // 0..24 填满 5×5，中心改成 0；期望值是 Pillow MedianFilter(3) 的实际输出
    let mut img = rgba(5, 5);
    for y in 0..5u32 {
        for x in 0..5u32 {
            let v = (y * 5 + x) as u8;
            img.put_pixel(x, y, Rgba([v, v, v, 255]));
        }
    }
    img.put_pixel(2, 2, Rgba([0, 0, 0, 255]));

    let out = pixel::median3_rgb(&img);
    let got: Vec<Vec<u8>> = (0..5)
        .map(|y| (0..5).map(|x| out.get_pixel(x, y)[0]).collect())
        .collect();
    assert_eq!(
        got,
        vec![
            vec![1, 2, 3, 4, 4],
            vec![5, 5, 6, 7, 9],
            vec![10, 10, 11, 13, 14],
            vec![15, 16, 17, 18, 19],
            vec![20, 20, 21, 22, 23],
        ]
    );
}

#[test]
fn quantize_maps_near_black_to_darkest_palette_color() {
    // 色板只有 32 项时，近黑应该落到 (24,20,37)，而不是被补位的纯黑吸走
    let mut img = rgba(2, 1);
    img.put_pixel(0, 0, Rgba([23, 13, 11, 255]));
    img.put_pixel(1, 0, Rgba([190, 74, 47, 255]));

    let out = pixel::quantize_rgb(&img, &pixel::ENDESGA_32);
    assert_eq!([out.get_pixel(0, 0)[0], out.get_pixel(0, 0)[1], out.get_pixel(0, 0)[2]], [24, 20, 37]);
    // 色板内的颜色必须映射到自己
    assert_eq!([out.get_pixel(1, 0)[0], out.get_pixel(1, 0)[1], out.get_pixel(1, 0)[2]], [190, 74, 47]);
}

#[test]
fn label_components_is_four_connected() {
    // 两个 2×2 块 + 一对只在对角相邻的像素
    let mut mask = vec![false; 25];
    for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        mask[y * 5 + x] = true;
    }
    for (x, y) in [(4, 0), (3, 1)] {
        mask[y * 5 + x] = true;
    }
    let lab = pixel::label_components(&mask, 5, 5);
    assert_eq!(lab.comps.len() - 1, 3, "对角接触在 4 连通下算两块");
    assert_eq!(lab.comps[1].area, 4);
    assert_eq!(lab.comps[2].area, 1);
    assert_eq!(lab.comps[3].area, 1);
}

#[test]
fn keep_largest_drops_distant_blob_but_keeps_fragments_inside_bbox() {
    // 一个 6×6 的空心方框（面积 20）、方框内部的孤立点、以及远离的孤立点
    let mut img = rgba(20, 20);
    for y in 2..8u32 {
        for x in 2..8u32 {
            if x == 2 || x == 7 || y == 2 || y == 7 {
                img.put_pixel(x, y, Rgba([200, 100, 50, 255]));
            }
        }
    }
    img.put_pixel(4, 4, Rgba([200, 100, 50, 255])); // 在方框包围盒内
    img.put_pixel(18, 18, Rgba([200, 100, 50, 255])); // 远离

    let (out, purity, dropped) = pixel::keep_largest(&img);
    assert_eq!(dropped, 1, "只该丢掉远离的那一块");
    assert_eq!(out.get_pixel(18, 18)[3], 0);
    assert_eq!(out.get_pixel(2, 2)[3], 255);
    assert_eq!(out.get_pixel(4, 4)[3], 255, "包围盒内的碎片算同一个物件");
    assert!((purity - 21.0 / 22.0).abs() < 1e-6, "purity = {purity}");
}

#[test]
fn trim_crops_to_content_and_pads_to_square() {
    // 3 宽 2 高的内容放在 (2,3)，margin=1 → 边长 max(3,2)+2 = 5
    let mut img = rgba(10, 10);
    for y in 3..5u32 {
        for x in 2..5u32 {
            img.put_pixel(x, y, Rgba([10, 20, 30, 255]));
        }
    }
    let out = pixel::trim(&img, 1);
    assert_eq!(out.dimensions(), (5, 5));
    // 水平方向 3 宽居中到 5：偏移 1；垂直 2 高居中：偏移 1（向下取整）
    assert_eq!(out.get_pixel(1, 1)[3], 255);
    assert_eq!(out.get_pixel(0, 0)[3], 0);
    assert_eq!(out.get_pixel(3, 2)[3], 255);
}

#[test]
fn score_penalises_sheet_like_candidates() {
    let single = pixel::Metrics { purity: 1.0, dropped: 0, fg: 0.3, bbox_cov: 0.4, instances: 1 };
    let sheet = pixel::Metrics { purity: 1.0, dropped: 0, fg: 0.9, bbox_cov: 1.0, instances: 6 };
    assert!(pixel::score(&single) > 0.9);
    assert!(pixel::score(&sheet) < 0.3, "铺满画布的网格图要被打低分");
}

#[test]
fn score_penalises_unmatted_background() {
    // 抠图没去掉白底：前景铺满画框、轮廓是个方块，但包围盒没到 0.9，
    // 只靠旧的 bbox 规则会拿到满分。
    let plate = pixel::Metrics { purity: 1.0, dropped: 0, fg: 0.74, bbox_cov: 0.76, instances: 1 };
    let object = pixel::Metrics { purity: 1.0, dropped: 0, fg: 0.23, bbox_cov: 0.25, instances: 1 };
    assert!(
        pixel::score(&plate) < 0.3,
        "白底没抠掉的方块要被打低分，实际 {}",
        pixel::score(&plate)
    );
    assert!(pixel::score(&object) > 0.9, "正常单物件不该被这条规则误伤");
}

#[test]
fn cutout_removes_background_but_keeps_enclosed_same_color() {
    // 白底上一个深色方块，方块内部再挖一块白（面积小，不该被当背景删掉）
    let mut img = rgba(40, 40);
    for p in img.pixels_mut() {
        *p = Rgba([245, 245, 245, 255]);
    }
    for y in 10..30u32 {
        for x in 10..30u32 {
            img.put_pixel(x, y, Rgba([80, 60, 40, 255]));
        }
    }
    for y in 18..21u32 {
        for x in 18..21u32 {
            img.put_pixel(x, y, Rgba([245, 245, 245, 255]));
        }
    }

    let out = pixel::cutout(&img, 45);
    assert_eq!(out.get_pixel(0, 0)[3], 0, "背景应该被抠掉");
    assert_eq!(out.get_pixel(12, 12)[3], 255, "物件本体保留");
    assert_eq!(out.get_pixel(19, 19)[3], 255, "物件内部的小块同色区域不该被删");
}
