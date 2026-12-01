//! 素材库界面：左边素材列表，中间画布，右边检查器。

use std::collections::{BTreeMap, BTreeSet};

use justanimate_core as core;
use rune::tok;
use rune::{Color, Cx, El, Icon, ImageFilter, Pixels, ScrollSpec, col, el, icon, row, spacer, text, text_input};
use rune_kit::{Kit, Select};

use crate::{State, Zoom};

static MAGNIFIER: Icon = Icon {
    name: "ja-magnifier",
    view: 16.0,
    body: r#"<circle cx="7" cy="7" r="4.2" stroke="currentColor" stroke-width="1.4" fill="none"/><path d="M10.2 10.2L13.8 13.8" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

/// 左栏宽度。
const LEFT_W: f32 = 236.0;
/// 右栏宽度。
const RIGHT_W: f32 = 240.0;
/// 画布方块的边长。
const BOARD: f32 = 380.0;
/// 每栏顶部条的高度。
const BAR_H: f32 = 44.0;

/// 设计稿里的配色，按明暗主题各一套。
struct Skin {
    page: Color,
    panel: Color,
    text: Color,
    muted: Color,
    faint: Color,
    line: Color,
    chip: Color,
    accent: Color,
    accent_soft: Color,
}

impl Skin {
    fn new(dark: bool) -> Skin {
        if dark {
            Skin {
                page: rgb(0x17, 0x16, 0x1a),
                panel: rgb(0x1d, 0x1c, 0x21),
                text: rgb(0xed, 0xea, 0xf0),
                muted: rgb(0xb3, 0xaf, 0xba),
                faint: rgb(0x8b, 0x87, 0x94),
                line: Color { r: 1.0, g: 1.0, b: 1.0, a: 0.09 },
                chip: Color { r: 1.0, g: 1.0, b: 1.0, a: 0.06 },
                accent: rgb(0xe0, 0x80, 0x3f),
                accent_soft: Color { r: 0.88, g: 0.50, b: 0.25, a: 0.18 },
            }
        } else {
            Skin {
                page: rgb(0xf2, 0xf2, 0xf3),
                panel: rgb(0xff, 0xff, 0xff),
                text: rgb(0x17, 0x17, 0x1a),
                muted: rgb(0x55, 0x55, 0x5f),
                faint: rgb(0x6b, 0x6b, 0x76),
                line: rgb(0xe3, 0xe3, 0xe6),
                chip: rgb(0xf1, 0xf1, 0xf3),
                accent: rgb(0xb4, 0x53, 0x1f),
                accent_soft: Color { r: 0.71, g: 0.33, b: 0.12, a: 0.10 },
            }
        }
    }
}

/// Rune 的 Color 是线性 sRGB，写十六进制颜色要先把 sRGB 解码成线性。
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: srgb_to_linear(r as f32 / 255.0),
        g: srgb_to_linear(g as f32 / 255.0),
        b: srgb_to_linear(b as f32 / 255.0),
        a: 1.0,
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let skin = Skin::new(dark);
    let k = Kit::neutral(dark);
    let visible = s.visible();
    let mut layer = Vec::new();

    let body = row()
        .w_full()
        .h_full()
        .fill(skin.page)
        .child(left_panel(s, &skin, &k, &visible, &mut layer))
        .child(el().w(1.0).h_full().fill(skin.line))
        .child(center_panel(s, &skin, &k))
        .child(el().w(1.0).h_full().fill(skin.line))
        .child(right_panel(s, &skin, &k));

    rune_kit::root(body, layer)
}


// ---------------------------------------------------------------- 左栏

fn left_panel(s: &State, skin: &Skin, k: &Kit, visible: &[usize], layer: &mut Vec<El>) -> El {
    let mut rows = col().key("rows").w_full().gap(2.0).padding(8.0);
    for &i in visible {
        rows = rows.child(asset_row(s, skin, k, i));
    }

    col()
        .key("left")
        .w(LEFT_W)
        .h_full()
        .min_h(0.0)
        .fill(skin.panel)
        .child(
            row()
                .w_full()
                .h(BAR_H)
                .pl(78.0)
                .pr(12.0)
                .center_y()
                .gap(6.0)
                .window_drag()
                .child(text("justanimate").font(k.ty.ui_medium).color(skin.text))
                .child(
                    text(format!("{} 个素材", s.assets.len()))
                        .font(k.ty.small)
                        .color(skin.faint),
                ),
        )
        .child(search_field(s, skin, k))
        .child(category_select(s, skin, k, layer))
        .child(rows.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn search_field(s: &State, skin: &Skin, k: &Kit) -> El {
    row()
        .key("search-box")
        .w_full()
        .h(28.0)
        .mx(12.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(7.0)
        .fill(skin.chip)
        .child(icon(&MAGNIFIER, 13.0).color(skin.faint).a11y_hidden())
        .child(
            text_input(&s.search, k.ty.ui_compact)
                .key("search")
                .label("搜索素材")
                .placeholder("搜索", skin.faint)
                .color(skin.text)
                .grow(1.0)
                .on_edit(|s: &mut State| &mut s.search),
        )
}

/// 分类筛选：一个下拉，标签再多也只占一行。
fn category_select(s: &State, skin: &Skin, k: &Kit, layer: &mut Vec<El>) -> El {
    // 选项是所有素材上用到的标签，不是 slug
    let mut names: BTreeSet<String> = BTreeSet::new();
    for list in s.tags.values() {
        names.extend(list.iter().cloned());
    }
    let mut options: Vec<String> = vec!["全部分类".to_string()];
    options.extend(names);
    let current = s.tag.clone().unwrap_or_else(|| "全部分类".to_string());

    row().key("category-row").w_full().px(12.0).pb(8.0).child(
        Select::new("category", &options)
            .placeholder("全部分类")
            .current(Some(current.as_str()))
            .open(s.category_open)
            .width(LEFT_W - 24.0)
            .on_toggle(|s: &mut State| s.category_open = !s.category_open)
            .on_close(|s: &mut State| s.category_open = false)
            .on_choose(|s: &mut State, value: &str, _| {
                s.tag = (value != "全部分类").then(|| value.to_string());
                s.category_open = false;
            })
            .build(k, layer),
    )
}

fn asset_row(s: &State, skin: &Skin, k: &Kit, i: usize) -> El {
    let asset = &s.assets[i];
    let selected = i == s.selected;
    let (tw, th) = fit(asset.frame(0), 26.0);
    el()
        .key(format!("card-{i}"))
        .w_full()
        .h(44.0)
        .px(8.0)
        .gap(9.0)
        .center_y()
        .radius(7.0)
        .role("button")
        .focusable(true)
        .label(asset.name.clone())
        .fill(if selected { skin.accent_soft } else { Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 } })
        .on_press(move |s: &mut State| s.select(i))
        .child(
            el()
                .size(30.0, 30.0)
                .radius(6.0)
                .fill(skin.chip)
                .center()
                .child(
                    el()
                        .size(tw, th)
                        .pixels(asset.frame(0))
                        .image_filter(ImageFilter::Nearest),
                ),
        )
        .child(
            text(asset.name.clone())
                .font(if selected { k.ty.text_small_medium } else { k.ty.text_small })
                .color(if selected { skin.accent } else { skin.text })
                .grow(1.0),
        )
        .child(
            text(asset.size.to_string())
                .font(k.ty.small)
                .color(if selected { skin.accent } else { skin.faint }),
        )
}

fn composer(s: &State, skin: &Skin, k: &Kit) -> El {
    let c = &skin;
    let running = s.status.is_running();

    let mut generate = el()
        .key("generate")
        .h(28.0)
        .px(16.0)
        .center()
        .radius(7.0)
        .role("button")
        .focusable(true)
        .label("生成")
        .fill(if running { c.chip } else { c.accent })
        .child(
            text(format!("生成 {} px", s.size))
                .font(k.ty.ui_compact)
                .color(if running { c.faint } else { rgb(0xff, 0xff, 0xff) }),
        );
    if !running {
        generate = generate.on_press(|s: &mut State| crate::generate(s));
    }

    let mut batch = el()
        .key("batch")
        .h(28.0)
        .px(14.0)
        .center()
        .radius(7.0)
        .role("button")
        .focusable(true)
        .label("批量生成")
        .fill(c.chip)
        .child(text("批量").font(k.ty.ui_compact).color(if running { c.faint } else { c.text }));
    if !running {
        batch = batch.on_press(|s: &mut State| crate::generate_batch(s));
    }

    col()
        .key("composer")
        .w_full()
        .max_w(560.0)
        .gap(8.0)
        .py(14.0)
        .child(
            text_input(&s.subject, k.ty.ui_compact)
                .key("subject")
                .label("物件描述")
                .placeholder("一行一个，例如 a rusty water can", c.faint)
                .color(c.text)
                .h(56.0)
                .padding(8.0)
                .radius(8.0)
                .fill(c.chip)
                .on_edit(|s: &mut State| &mut s.subject)
                .on_submit(|s: &mut State, _| s.subject.insert("\n")),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(size_chips(s, skin, k))
                .child(spacer())
                .child(status_text(s, skin, k))
                .child(batch)
                .child(generate),
        )
}

fn size_chips(s: &State, skin: &Skin, k: &Kit) -> El {
    let mut row = row().key("sizes").gap(2.0).center_y().radius(7.0).padding(2.0).fill(skin.chip);
    for size in core::SIZES {
        let active = s.size == size;
        row = row.child(
            el()
                .key(format!("size-{size}"))
                .h(22.0)
                .px(10.0)
                .center()
                .radius(6.0)
                .role("button")
                .focusable(true)
                .label(format!("{size} px"))
                .fill(if active { skin.panel } else { Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 } })
                .child(
                    text(size.to_string())
                        .font(if active { k.ty.small_medium } else { k.ty.small })
                        .color(if active { skin.accent } else { skin.faint }),
                )
                .on_press(move |s: &mut State| s.size = size),
        );
    }
    row
}

fn status_text(s: &State, skin: &Skin, k: &Kit) -> El {
    let message = if s.status.is_running() {
        let progress = s.progress.lock().unwrap();
        if progress.total > 0 {
            format!("批量生成中 {}/{}：{}", progress.done + 1, progress.total, progress.current)
        } else {
            s.status.text()
        }
    } else {
        s.status.text()
    };
    let color = if s.status.is_error() {
        rgb(0xc0, 0x39, 0x2b)
    } else {
        skin.faint
    };
    text(message).font(k.ty.small).color(color).max_lines(2)
}

// ---------------------------------------------------------------- 中间画布

fn center_panel(s: &State, skin: &Skin, k: &Kit) -> El {
    let name = s
        .assets
        .get(s.selected)
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "素材库".to_string());

    col()
        .key("center")
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .fill(skin.panel)
        .child(
            row()
                .w_full()
                .h(BAR_H)
                .px(14.0)
                .gap(10.0)
                .center_y()
                .window_drag()
                .child(text(name).font(k.ty.ui_medium).color(skin.text))
                .child(spacer())
                .child(
                    text(format!("{} × {}", s.size, s.size))
                        .font(k.ty.small)
                        .color(skin.faint),
                )
                .child(zoom_chips(s, skin, k)),
        )
        .child(if s.candidates.is_empty() {
            canvas(s, skin, k)
        } else {
            candidates(s, skin, k)
        })
        .child(el().w_full().h(1.0).fill(skin.line))
        .child(
            row()
                .key("composer-row")
                .w_full()
                .px(20.0)
                .center()
                .child(composer(s, skin, k)),
        )
}

fn zoom_chips(s: &State, skin: &Skin, k: &Kit) -> El {
    let mut row = row().key("zoom").gap(2.0).center_y().radius(6.0).padding(2.0).fill(skin.chip);
    for zoom in [Zoom::Fit, Zoom::Actual, Zoom::Four] {
        let active = s.zoom == zoom;
        row = row.child(
            el()
                .key(format!("zoom-{}", zoom.key()))
                .h(20.0)
                .px(8.0)
                .center()
                .radius(5.0)
                .role("button")
                .focusable(true)
                .label(zoom.label())
                .fill(if active { skin.panel } else { Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 } })
                .child(
                    text(zoom.label())
                        .font(k.ty.small)
                        .color(if active { skin.text } else { skin.muted }),
                )
                .on_press(move |s: &mut State| s.zoom = zoom),
        );
    }
    row
}

fn canvas(s: &State, skin: &Skin, k: &Kit) -> El {
    let Some(asset) = s.assets.get(s.selected) else {
        return col()
            .key("canvas")
            .grow(1.0)
            .min_h(0.0)
            .center()
            .child(text("还没有素材，在左边输入描述点「生成」").font(k.ty.ui).color(skin.muted));
    };

    let frame = asset.frame(s.preview_frame);
    let (fw, fh) = frame.size();
    let scale = match s.zoom {
        Zoom::Fit => ((BOARD - 48.0) / fw.max(fh).max(1) as f32).floor().max(1.0),
        Zoom::Actual => 1.0,
        Zoom::Four => 4.0,
    };
    let (dw, dh) = (fw as f32 * scale, fh as f32 * scale);

    col()
        .key("canvas")
        .grow(1.0)
        .min_h(0.0)
        .center()
        .child(
            el()
                .key("board")
                .size(BOARD, BOARD)
                .radius(14.0)
                .fill(skin.panel)
                .border(1.0, skin.line)
                .center()
                .child(
                    el()
                        .key("stage-sprite")
                        .size(dw, dh)
                        .pixels(frame)
                        .image_filter(ImageFilter::Nearest),
                ),
        )
        .child(
            text(format!("{}%", (scale * 100.0).round() as i32))
                .font(k.ty.small)
                .color(skin.faint),
        )
}

fn candidates(s: &State, skin: &Skin, k: &Kit) -> El {
    let mut strip = row().gap(14.0).center_y();
    for (i, candidate) in s.candidates.iter().enumerate() {
        let picked = i == s.picked;
        strip = strip.child(
            col()
                .key(format!("cand-{i}"))
                .gap(6.0)
                .center()
                .role("button")
                .focusable(true)
                .label(format!("候选 {i}"))
                .on_press(move |s: &mut State| s.picked = i)
                .child(
                    el()
                        .size(136.0, 136.0)
                        .radius(12.0)
                        .fill(skin.chip)
                        .border(
                            if picked { 2.0 } else { 1.0 },
                            if picked { skin.accent } else { skin.line },
                        )
                        .center()
                        .child(
                            el()
                                .size(112.0, 112.0)
                                .pixels(&candidate.pixels)
                                .image_filter(ImageFilter::Nearest),
                        ),
                )
                .child(
                    text(format!("{:.2}", candidate.score))
                        .font(k.ty.small)
                        .color(if picked { skin.accent } else { skin.muted }),
                ),
        );
    }

    col()
        .key("candidates")
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(16.0)
        .child(text("挑一张存进素材库").font(k.ty.ui_medium).color(skin.text))
        .child(strip)
        .child(
            el()
                .key("save")
                .h(28.0)
                .px(14.0)
                .center()
                .radius(7.0)
                .role("button")
                .focusable(true)
                .label("保存到素材库")
                .fill(skin.accent)
                .child(text("保存到素材库").font(k.ty.ui_compact).color(rgb(0xff, 0xff, 0xff)))
                .on_press(|s: &mut State| crate::save_picked(s)),
        )
}

// ---------------------------------------------------------------- 右栏

fn right_panel(s: &State, skin: &Skin, k: &Kit) -> El {
    let body = match s.assets.get(s.selected) {
        Some(asset) => col()
            .w_full()
            .gap(12.0)
            .child(kv("名称", asset.name.clone(), skin, k))
            .child(kv("尺寸", format!("{} × {} px", asset.size, asset.size), skin, k))
            .child(kv("文件", file_name(asset), skin, k))
            .child(el().w_full().h(1.0).fill(skin.line))
            .child(
                col()
                    .gap(6.0)
                    .child(text("动效").font(k.ty.small).color(skin.faint))
                    .child(animation_chips(asset, skin, k)),
            )
            .child(el().w_full().h(1.0).fill(skin.line))
            .child(
                col()
                    .gap(6.0)
                    .child(text("分类").font(k.ty.small).color(skin.faint))
                    .child(
                        row()
                            .key("tag-box")
                            .w_full()
                            .h(28.0)
                            .px(8.0)
                            .center_y()
                            .radius(6.0)
                            .fill(skin.chip)
                            .child(
                                text_input(&s.tag_input, k.ty.ui_compact)
                                    .key("tags")
                                    .label("分类")
                                    .placeholder("逗号分隔，回车保存", skin.faint)
                                    .color(skin.text)
                                    .grow(1.0)
                                    .on_edit(|s: &mut State| &mut s.tag_input)
                                    .on_submit(|s: &mut State, _| crate::save_tags(s)),
                            ),
                    ),
            ),
        None => col().child(text("没有选中素材").font(k.ty.small).color(skin.faint)),
    };

    col()
        .key("inspector")
        .w(RIGHT_W)
        .h_full()
        .min_h(0.0)
        .fill(skin.panel)
        .child(
            row()
                .w_full()
                .h(BAR_H)
                .px(14.0)
                .center_y()
                .window_drag()
                .child(text("检查器").font(k.ty.ui_compact).color(skin.muted)),
        )
        .child(el().w_full().h(1.0).fill(skin.line))
        .child(col().w_full().grow(1.0).padding(14.0).child(body))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .padding(14.0)
                .child(
                    el()
                        .key("export")
                        .w_full()
                        .h(28.0)
                        .center()
                        .radius(7.0)
                        .role("button")
                        .focusable(true)
                        .label("导出到 Godot")
                        .fill(skin.accent)
                        .child(text("导出到 Godot").font(k.ty.ui_compact).color(rgb(0xff, 0xff, 0xff)))
                        .on_press(|s: &mut State| crate::export_to_godot(s)),
                )
                .child(
                    el()
                        .key("delete")
                        .w_full()
                        .h(26.0)
                        .center()
                        .radius(7.0)
                        .role("button")
                        .focusable(true)
                        .label("移到废纸篓")
                        .fill(skin.chip)
                        .child(
                            text("移到废纸篓")
                                .font(k.ty.ui_compact)
                                .color(rgb(0xc0, 0x39, 0x2b)),
                        )
                        .on_press(|s: &mut State| crate::delete_selected(s)),
                ),
        )
}

fn kv(label: &str, value: String, skin: &Skin, k: &Kit) -> El {
    col()
        .w_full()
        .gap(2.0)
        .child(text(label).font(k.ty.small).color(skin.faint))
        .child(text(value).font(k.ty.text_small).color(skin.text))
}

fn animation_chips(asset: &crate::Asset, skin: &Skin, k: &Kit) -> El {
    let current = asset.animation;
    let options: [(&str, Option<core::Motion>); 4] = [
        ("无", None),
        ("浮动", Some(core::Motion::Bob)),
        ("呼吸", Some(core::Motion::Pulse)),
        ("闪烁", Some(core::Motion::Flicker)),
    ];

    let mut first = row().key("animation").gap(4.0).w_full();
    let mut second = row().gap(4.0).w_full();
    for (n, (label, motion)) in options.into_iter().enumerate() {
        let active = match (current, motion) {
            (None, None) => true,
            (Some(core::Animation::Motion(m, _)), Some(want)) => m == want,
            _ => false,
        };
        let chip = el()
            .key(format!("anim-{}", motion.map(core::Motion::as_str).unwrap_or("none")))
            .h(24.0)
            .px(9.0)
            .center()
            .radius(6.0)
            .role("button")
            .focusable(true)
            .label(label)
            .fill(if active { skin.accent_soft } else { skin.chip })
            .child(
                text(label)
                    .font(k.ty.small)
                    .color(if active { skin.accent } else { skin.muted }),
            )
            .on_press(move |s: &mut State| crate::set_animation(s, motion));
        if n < 3 {
            first = first.child(chip);
        } else {
            second = second.child(chip);
        }
    }

    let strip = matches!(current, Some(core::Animation::Strip(_)));
    second = second.child(
        el()
            .key("anim-strip")
            .h(24.0)
            .px(9.0)
            .center()
            .radius(6.0)
            .role("button")
            .focusable(true)
            .label("逐帧")
            .fill(if strip { skin.accent_soft } else { skin.chip })
            .child(
                text("逐帧")
                    .font(k.ty.small)
                    .color(if strip { skin.accent } else { skin.muted }),
            )
            .on_press(|s: &mut State| crate::set_strip_animation(s)),
    );

    col().gap(4.0).child(first).child(second)
}

/// 缩略图按比例塞进方框，可以缩小。
fn fit(pixels: &Pixels, box_side: f32) -> (f32, f32) {
    let (w, h) = pixels.size();
    if w == 0 || h == 0 {
        return (box_side, box_side);
    }
    let scale = box_side / w.max(h) as f32;
    ((w as f32 * scale).round().max(1.0), (h as f32 * scale).round().max(1.0))
}

fn file_name(asset: &crate::Asset) -> String {
    asset
        .path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

#[allow(dead_code)]
fn accent(_dark: bool) -> Color {
    tok::accent(0, false)
}
