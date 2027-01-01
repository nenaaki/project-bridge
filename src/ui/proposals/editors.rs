//! Claude Code から頼まれた、エディタの登録を承認する欄。

use gpui::{App, ClickEvent, Context, Div, Entity, Window, div, prelude::*, rgb};

use crate::launch::Editor;
use crate::state::LaunchState;
use crate::ui::theme;
use crate::ui::widgets::{ask, button, text};

pub struct EditorProposals {
    state: Entity<LaunchState>,
}

impl EditorProposals {
    pub fn new(state: Entity<LaunchState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state }
    }

    fn proposal(&self, i: usize, editor: &Editor, replaces: Option<&Editor>) -> Div {
        // 押したときに中身が入れ替わっていたら登録しないよう、見せたものを渡す
        let accept = |choose: bool| {
            let (state, editor) = (self.state.clone(), editor.clone());
            move |event: &ClickEvent, _: &mut Window, cx: &mut App| {
                // 2 度押しで、上に詰まってきた次の依頼まで承認しないようにする
                if event.click_count() == 1 {
                    state.update(cx, |state, cx| state.accept(&editor, choose, cx));
                }
            }
        };
        let declined = editor.clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::NOTICE))
            .child(text(
                format!(
                    "Claude Code から、エディタ「{}」の登録を頼まれています",
                    editor.name
                ),
                theme::NOTICE,
            ))
            .child(commands(editor, theme::TEXT))
            .children(replaces.map(|current| {
                div()
                    .child(
                        text("登録してある、次のものを置き換えます", theme::MUTED).text_sm(),
                    )
                    .child(commands(current, theme::MUTED))
            }))
            .child(
                text(
                    "登録すると、作業場所の箱のボタンでこのコマンドが動きます。頼んだ覚えのないものは断ってください。",
                    theme::MUTED,
                )
                .text_xs(),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button(("accept-use", i), "登録して使う", accept(true)))
                    .child(button(("accept", i), "登録だけする", accept(false)))
                    .child(button(
                        ("decline", i),
                        "断る",
                        ask(&self.state, move |state, cx| state.decline(&declined, cx)),
                    )),
            )
    }
}

/// コマンドの全体。長くても省かず、折り返して見せる
fn commands(editor: &Editor, color: u32) -> Div {
    div().text_sm().children(
        editor
            .commands()
            .map(|(label, command)| text(format!("{label}: {command}"), color)),
    )
}

impl Render for EditorProposals {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let error = state.error().filter(|_| !state.proposals().is_empty());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(error.map(|error| text(error.clone(), theme::NG)))
            .children(state.proposals().iter().enumerate().map(|(i, editor)| {
                let replaces = state.settings().find_editor(&editor.name);
                self.proposal(i, editor, replaces)
            }))
    }
}
