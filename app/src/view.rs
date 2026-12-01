//! View function for the app.

use justanimate_core as core;
use rune::tok::{self, type_};
use rune::{Cx, El, ImageFilter, ScrollSpec, col, el, row, spacer, text, text_input};

use crate::State;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let running = s.status.is_running();

    let header = row()
        .w_full()
        .center_y()
        .justify_between()
        .child(text("justanimate").font(type_::TITLE).color(t.text))
        .child(
            row()
                .gap(12.0)
                .center_y()
                .child(
                    text(format!("{} 个素材", s.assets.len()))
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                )
                .child(
                    el()
                        .key("export")
                        .h(30.0)
                        .px(12.0)
                        .center()
                        .radius(8.0)
                        .role("button")
                        .focusable(true)
                        .label("导出到 Godot")
                        .fill(t.control_off)
                        .child(text("导出到 Godot").font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| crate::export_to_godot(s)),
                ),
        );

    // 多行输入：一行一个描述。Return 换行，而不是提交。
    let field = text_input(&s.subject, type_::BODY)
        .key("subject")
        .label("物件描述")
        .placeholder("一行一个，例如 a rusty water can", t.text_secondary)
        .color(t.text)
        .grow(1.0)
        .h(76.0)
        .padding(12.0)
        .radius(9.0)
        .fill(t.card)
        .on_edit(|s: &mut State| &mut s.subject)
        .on_submit(|s: &mut State, _| s.subject.insert("\n"));

    // 生成是主操作，批量是次操作；跑起来的时候两个都变灰
    let action = |key: &'static str, label: &'static str, primary: bool| {
        let lit = primary && !running;
        let mut button = el()
            .key(key)
            .h(36.0)
            .px(14.0)
            .center()
            .radius(8.0)
            .role("button")
            .focusable(true)
            .label(label)
            .fill(if lit { accent } else { t.control_off })
            .child(text(label).font(type_::LABEL).color(if lit { t.bg } else { t.text }));
        button = match key {
            "generate" => button.on_press(|s: &mut State| crate::generate(s)),
            _ => button.on_press(|s: &mut State| crate::generate_batch(s)),
        };
        button
    };

    let buttons = col()
        .gap(4.0)
        .child(action("generate", "生成", true))
        .child(action("batch", "批量生成", false));

    let mut sizes = row().gap(6.0).center_y().child(
        text("尺寸")
            .font(type_::LABEL)
            .color(t.text_secondary),
    );
    for size in core::SIZES {
        let active = s.size == size;
        sizes = sizes.child(
            el()
                .key(format!("size-{size}"))
                .h(24.0)
                .px(10.0)
                .center()
                .radius(6.0)
                .role("button")
                .focusable(true)
                .label(format!("{size} px"))
                .fill(if active { accent } else { t.control_off })
                .child(
                    text(size.to_string())
                        .font(type_::LABEL)
                        .color(if active { t.bg } else { t.text }),
                )
                .on_press(move |s: &mut State| s.size = size),
        );
    }

    let status_row = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(sizes)
        .child(spacer())
        .child(status_text(s, t));

    let mut list = col().key("list").w_full().gap(6.0);
    for (i, asset) in s.assets.iter().enumerate() {
        let selected = i == s.selected && s.candidates.is_empty();
        let fill = if selected { accent.alpha(0.18) } else { t.card };
        list = list.child(
            row()
                .key(format!("asset-{i}"))
                .w_full()
                .h(52.0)
                .px(10.0)
                .gap(12.0)
                .center_y()
                .radius(8.0)
                .fill(fill)
                .role("button")
                .focusable(true)
                .label(asset.name.clone())
                .on_press(move |s: &mut State| s.select(i))
                .child(
                    el()
                        .key(format!("thumb-{i}"))
                        .size(40.0, 40.0)
                        .pixels(asset.frame(0))
                        .image_filter(ImageFilter::Nearest),
                )
                .child(
                    text(asset.name.clone())
                        .font(type_::BODY)
                        .grow(1.0)
                        .color(t.text),
                )
                .child(
                    text(asset.size.to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    let pane = if s.candidates.is_empty() {
        library_pane(s, t)
    } else {
        candidates_pane(s, t, accent)
    };

    col()
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(12.0)
        .fill(t.bg)
        .child(header)
        .child(row().w_full().gap(8.0).child(field).child(buttons))
        .child(status_row)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(18.0)
                .child(
                    col()
                        .w(320.0)
                        .h_full()
                        .min_h(0.0)
                        .child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0)),
                )
                .child(pane),
        )
}

/// 跑批量时显示「3/12：当前主题」，否则显示状态消息。
fn status_text(s: &State, t: tok::Theme) -> El {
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

    text(message).font(type_::LABEL).color(if s.status.is_error() {
        rune::Color { r: 0.88, g: 0.36, b: 0.34, a: 1.0 }
    } else {
        t.text_secondary
    })
}

/// 素材库里选中项的预览。
fn library_pane(s: &State, t: tok::Theme) -> El {
    let mut pane = col().key("preview-pane").grow(1.0).h_full().min_h(0.0).center().gap(12.0);
    match s.assets.get(s.selected) {
        Some(asset) => {
            pane = pane
                .child(
                    el()
                        .key("preview")
                        .size(320.0, 320.0)
                        .radius(10.0)
                        .fill(t.card)
                        .pixels(asset.frame(s.preview_frame))
                        .image_filter(ImageFilter::Nearest),
                )
                .child(text(asset.name.clone()).font(type_::BODY).color(t.text))
                .child(
                    text(asset.path.display().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                )
                .child(animation_chips(asset, t));
        }
        None => {
            pane = pane.child(text("还没有素材，输入描述点「生成」").color(t.text_secondary));
        }
    }
    pane
}

/// 动效选择：静态 / 浮动 / 呼吸 / 闪烁 / 逐帧。写进素材旁边的 `.anim`。
fn animation_chips(asset: &crate::Asset, t: tok::Theme) -> El {
    let current = asset.animation;
    let mut chips = row().key("animation").gap(6.0).center_y().child(
        text("动效")
            .font(type_::LABEL)
            .color(t.text_secondary),
    );
    let options: [(&str, Option<core::Motion>); 4] = [
        ("无", None),
        ("浮动", Some(core::Motion::Bob)),
        ("呼吸", Some(core::Motion::Pulse)),
        ("闪烁", Some(core::Motion::Flicker)),
    ];
    for (label, motion) in options {
        let active = match (current, motion) {
            (None, None) => true,
            (Some(core::Animation::Motion(m, _)), Some(want)) => m == want,
            _ => false,
        };
        let key = format!("anim-{}", motion.map(core::Motion::as_str).unwrap_or("none"));
        chips = chips.child(
            el()
                .key(key)
                .h(24.0)
                .px(10.0)
                .center()
                .radius(6.0)
                .role("button")
                .focusable(true)
                .label(label)
                .fill(if active { t.control_off } else { t.bg })
                .child(
                    text(label)
                        .font(type_::LABEL)
                        .color(if active { t.text } else { t.text_secondary }),
                )
                .on_press(move |s: &mut State| crate::set_animation(s, motion)),
        );
    }

    // 逐帧：帧数由横条图的宽高比推出来，点了才校验
    let strip = matches!(current, Some(core::Animation::Strip(_)));
    chips.child(
        el()
            .key("anim-strip")
            .h(24.0)
            .px(10.0)
            .center()
            .radius(6.0)
            .role("button")
            .focusable(true)
            .label("逐帧")
            .fill(if strip { t.control_off } else { t.bg })
            .child(
                text("逐帧")
                    .font(type_::LABEL)
                    .color(if strip { t.text } else { t.text_secondary }),
            )
            .on_press(|s: &mut State| crate::set_strip_animation(s)),
    )
}

/// 刚生成的候选：点选一张，再保存进素材库。
fn candidates_pane(s: &State, t: tok::Theme, accent: rune::Color) -> El {
    let mut strip = row().gap(10.0).center();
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
                        .size(96.0, 96.0)
                        .radius(8.0)
                        .fill(if picked { accent.alpha(0.25) } else { t.card })
                        .pixels(&candidate.pixels)
                        .image_filter(ImageFilter::Nearest),
                )
                .child(
                    text(format!("{:.2}", candidate.score))
                        .font(type_::LABEL)
                        .color(if picked { accent } else { t.text_secondary }),
                ),
        );
    }

    col()
        .key("candidates")
        .grow(1.0)
        .h_full()
        .center()
        .gap(14.0)
        .child(text("候选").font(type_::BODY).color(t.text))
        .child(strip)
        .child(
            el()
                .key("save")
                .h(36.0)
                .px(16.0)
                .center()
                .radius(9.0)
                .role("button")
                .focusable(true)
                .label("保存到素材库")
                .fill(accent)
                .child(text("保存到素材库").font(type_::LABEL).color(t.bg))
                .on_press(|s: &mut State| crate::save_picked(s)),
        )
}
