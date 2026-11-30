//! View function for the app.

use rune::tok::{self, type_};
use rune::{Cx, El, ImageFilter, ScrollSpec, col, el, row, text, text_input};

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

    let field = text_input(&s.subject, type_::BODY)
        .key("subject")
        .label("物件描述")
        .placeholder("例如 a rusty water can", t.text_secondary)
        .color(t.text)
        .grow(1.0)
        .h(40.0)
        .padding(12.0)
        .radius(9.0)
        .fill(t.card)
        .on_edit(|s: &mut State| &mut s.subject)
        .on_submit(|s: &mut State, _| crate::generate(s));

    let button = el()
        .key("generate")
        .h(40.0)
        .px(18.0)
        .center()
        .radius(9.0)
        .role("button")
        .focusable(true)
        .label("生成")
        .fill(if running { t.control_off } else { accent })
        .child(
            text(if running { "生成中…" } else { "生成" })
                .font(type_::LABEL)
                .color(t.bg),
        )
        .on_press(|s: &mut State| crate::generate(s));

    let status = text(s.status.text()).font(type_::LABEL).color(if s.status.is_error() {
        rune::Color { r: 0.88, g: 0.36, b: 0.34, a: 1.0 }
    } else {
        t.text_secondary
    });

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
                .on_press(move |s: &mut State| s.selected = i)
                .child(
                    el()
                        .key(format!("thumb-{i}"))
                        .size(40.0, 40.0)
                        .pixels(&asset.pixels)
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
        .child(row().w_full().gap(8.0).child(field).child(button))
        .child(status)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .gap(18.0)
                .child(
                    col()
                        .w(320.0)
                        .h_full()
                        .child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0)),
                )
                .child(pane),
        )
}

/// 素材库里选中项的预览。
fn library_pane(s: &State, t: tok::Theme) -> El {
    let mut pane = col().key("preview-pane").grow(1.0).h_full().center().gap(12.0);
    match s.assets.get(s.selected) {
        Some(asset) => {
            pane = pane
                .child(
                    el()
                        .key("preview")
                        .size(320.0, 320.0)
                        .radius(10.0)
                        .fill(t.card)
                        .pixels(&asset.pixels)
                        .image_filter(ImageFilter::Nearest),
                )
                .child(text(asset.name.clone()).font(type_::BODY).color(t.text))
                .child(
                    text(asset.path.display().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                );
        }
        None => {
            pane = pane.child(text("还没有素材，输入描述点「生成」").color(t.text_secondary));
        }
    }
    pane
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
