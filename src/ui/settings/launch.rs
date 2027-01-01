//! 作業場所から起動するもの（Claude Code・エディタ）の欄。

use gpui::{AnyElement, Context, Div, Entity, Window, div, prelude::*, px};

use super::section;
use crate::launch::{ClaudeIn, Editor};
use crate::state::LaunchState;
use crate::ui::theme;
use crate::ui::widgets::{ask, chip, text};

pub struct LaunchSection {
    state: Entity<LaunchState>,
}

impl LaunchSection {
    pub fn new(state: Entity<LaunchState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }
}

fn row(title: &'static str, choices: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(px(150.)).flex_shrink_0().text_sm().child(title))
        .children(choices)
}

impl Render for LaunchSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let claude = ClaudeIn::ALL.map(|choice| {
            chip(choice.name(), choice.name(), state.claude_in() == choice)
                .on_click(ask(&self.state, move |state, cx| {
                    state.set_claude_in(choice, cx)
                }))
                .into_any_element()
        });
        let editors = Editor::ALL.map(|editor| {
            if !state.has(editor) {
                let missing = format!("{}（見つかりません）", editor.name());
                return text(missing, theme::MUTED).text_sm().into_any_element();
            }
            chip(editor.name(), editor.name(), state.editor() == Some(editor))
                .on_click(ask(&self.state, move |state, cx| {
                    state.set_editor(editor, cx)
                }))
                .into_any_element()
        });
        let error = state.error().cloned();
        let ok = error.is_some().then_some(false);
        let note = "案件の画面の、作業場所の箱から起動します。";
        section("作業場所から起動するもの", error.unwrap_or(note.into()), ok)
            .child(row("Claude Code", claude))
            .child(row("エディタ", editors))
            .child(
                text(
                    "WSL の作業場所では、Claude Code はいつもターミナルで始めます。",
                    theme::MUTED,
                )
                .text_xs(),
            )
    }
}
