//! どの画面でも使う部品。押したときの処理は、画面の `cx.listener` か `ask` で渡す。

use gpui::{
    App, ClickEvent, Context, Div, ElementId, Entity, SharedString, Stateful, Window, div,
    prelude::*, rgb,
};

use super::theme;

/// 押されたら、`target` に `work` を頼む
pub fn ask<T: 'static>(
    target: &Entity<T>,
    work: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let target = target.clone();
    move |_, _, cx| target.update(cx, |target, cx| work(target, cx))
}

/// ボタン
pub fn button(
    id: impl Into<ElementId>,
    label: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(theme::BUTTON))
        .hover(|s| s.bg(rgb(theme::BUTTON_HOVER)))
        .cursor_pointer()
        .text_color(rgb(theme::TEXT))
        .child(label)
        .on_click(on_click)
}

/// 文字だけの小さなボタン
pub fn link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .text_xs()
        .text_color(rgb(theme::FOCUS))
        .cursor_pointer()
        .hover(|s| s.text_color(rgb(theme::TEXT)))
        .child(label.into())
        .on_click(move |event, window, cx| {
            // 箱の中にあるとき、箱を押したことにしない
            cx.stop_propagation();
            on_click(event, window, cx)
        })
}

/// 小さな札（公開・非公開、権限など）
pub fn badge(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .flex_shrink_0()
        // 箱より長いものは、後ろを省く
        .max_w_full()
        .truncate()
        .px_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(color))
        .text_xs()
        .text_color(rgb(color))
        .child(text.into())
}

/// 押して選ぶ札
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(if on { theme::FOCUS } else { theme::MUTED }))
        .bg(rgb(if on { theme::OVER } else { theme::INPUT }))
        .text_sm()
        .text_color(rgb(if on { theme::TEXT } else { theme::MUTED }))
        .cursor_pointer()
        .max_w_full()
        .truncate()
        .child(label.into())
}

/// 色を付けた文
pub fn text(text: impl Into<SharedString>, color: u32) -> Div {
    div().text_color(rgb(color)).child(text.into())
}

/// 使えるかどうかの印（None は確認中）
pub fn mark(ok: Option<bool>) -> &'static str {
    match ok {
        None => "…",
        Some(true) => "✓",
        Some(false) => "✗",
    }
}
