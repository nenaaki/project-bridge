//! キーやアドレスを貼る 1 行の入力欄（英数字・Backspace・Ctrl+V だけ）。
//! 日本語を打つところには `text_input.rs` を使う。

use gpui::{Context, FocusHandle, KeyDownEvent, Window, div, prelude::*, rgb};

use crate::ui::theme;

/// 画面に出す ● の数の上限
const MASK_MAX: usize = 16;

pub struct PlainInput {
    id: &'static str,
    value: String,
    placeholder: &'static str,
    /// 中身を画面に出さない（API キーなど）
    secret: bool,
    focus: FocusHandle,
}

impl PlainInput {
    pub fn new(id: &'static str, placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            id,
            value: String::new(),
            placeholder,
            secret: false,
            focus: cx.focus_handle(),
        }
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(&mut self, value: String, cx: &mut Context<Self>) {
        self.value = value;
        cx.notify();
    }

    pub fn set_placeholder(&mut self, placeholder: &'static str, cx: &mut Context<Self>) {
        self.placeholder = placeholder;
        cx.notify();
    }

    /// キー入力（文字・Backspace・Ctrl+V）
    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let m = &keystroke.modifiers;
        if (m.control || m.platform) && keystroke.key == "v" {
            if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.value.push_str(pasted.trim());
            }
        } else if keystroke.key == "backspace" {
            self.value.pop();
        } else if !m.control
            && !m.platform
            && let Some(ch) = &keystroke.key_char
        {
            self.value.extend(ch.chars().filter(|c| !c.is_control()));
        } else {
            return;
        }
        cx.notify();
    }
}

impl Render for PlainInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let shown = if self.value.is_empty() {
            div().text_color(rgb(theme::MUTED)).child(self.placeholder)
        } else if self.secret {
            div().child(masked(self.value.chars().count()))
        } else {
            div().child(self.value.clone())
        };
        div()
            .id(self.id)
            .track_focus(&self.focus)
            .flex_1()
            // 中身の長さで欄が広がり、横のボタンが押し出されないようにする
            .min_w_0()
            .overflow_hidden()
            .truncate()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(if focused { theme::FOCUS } else { theme::INPUT }))
            .bg(rgb(theme::INPUT))
            .cursor_text()
            .on_click(cx.listener(|input, _, window, cx| window.focus(&input.focus, cx)))
            .on_key_down(cx.listener(|input, event, _, cx| input.on_key(event, cx)))
            .child(shown)
    }
}

/// 秘密のものの代わりに出す文字列。中身は出さず、長さだけを示す。
/// 長くても欄に収まるよう、● は一定の数までにして文字数を添える
fn masked(len: usize) -> String {
    if len <= MASK_MAX {
        "●".repeat(len)
    } else {
        format!("{}…（{len} 文字）", "●".repeat(MASK_MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_key_and_caps_length() {
        assert_eq!(masked(0), "");
        assert_eq!(masked(3), "●●●");
        assert_eq!(masked(MASK_MAX), "●".repeat(MASK_MAX));
        assert_eq!(masked(64), format!("{}…（64 文字）", "●".repeat(MASK_MAX)));
    }
}
