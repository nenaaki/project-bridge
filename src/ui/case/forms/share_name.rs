//! 共有フォルダの変数名の入力。図の、その共有フォルダの箱の中に出す。
//! 「決定」か Enter を押すまでは保存しない。

use gpui::{App, Context, Entity, EventEmitter, Window, canvas, div, prelude::*, rgb};

use super::Done;
use crate::state::Workspace;
use crate::ui::scroll::{self, SharedWheel};
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::theme;
use crate::ui::widgets::link;

pub struct ShareNameForm {
    workspace: Entity<Workspace>,
    share: String,
    name: Entity<TextInput>,
    /// はじめに入れておく名前（入力を始めたら None）
    initial: Option<String>,
    /// 決められなかった理由
    error: Option<String>,
    wheel: SharedWheel,
    /// 次に描くとき、見えるところまで画面を動かすか
    reveal: bool,
}

impl EventEmitter<Done> for ShareNameForm {}

impl ShareNameForm {
    pub fn new(
        workspace: Entity<Workspace>,
        share: String,
        wheel: SharedWheel,
        cx: &mut Context<Self>,
    ) -> Self {
        let case = workspace.read(cx).current_case();
        let now = case.and_then(|case| case.share_name(&share));
        let initial = Some(now.unwrap_or_default().to_string());
        let name = cx.new(|cx| TextInput::new("変数名（例: DOCS_ROOT）", cx));
        cx.subscribe(&name, |form, _, event, cx| match event {
            InputEvent::Changed => {
                form.error = None;
                cx.notify();
            }
            InputEvent::Submitted => form.finish(cx),
            InputEvent::Cancelled => cx.emit(Done),
        })
        .detach();
        Self {
            workspace,
            share,
            name,
            initial,
            error: None,
            wheel,
            reveal: true,
        }
    }

    pub fn share(&self) -> &str {
        &self.share
    }

    pub fn has_error(&self) -> bool {
        self.error.is_some()
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        let case = self.workspace.read(cx).current_case();
        let checked = case.map_or(Ok(()), |case| case.check_share_name(&self.share, &name));
        if let Err(error) = checked {
            self.error = Some(error);
            self.reveal = true;
            cx.notify();
            return;
        }
        self.workspace.update(cx, |workspace, cx| {
            workspace.edit_current(|cases, id| cases.set_share_name(id, &self.share, &name), cx)
        });
        cx.emit(Done);
    }

    /// 箱に出たら、そのまま打てるようにする（フォルダを選び終えたときは、画面の外から開くため）
    fn start(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(initial) = self.initial.take() {
            let name = self.name.clone();
            window.defer(cx, move |window, cx| {
                name.update(cx, |input, cx| input.start(&initial, window, cx))
            });
        }
    }
}

impl Render for ShareNameForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.start(window, cx);
        let reveal = std::mem::take(&mut self.reveal).then(|| {
            let wheel = self.wheel.clone();
            canvas(
                move |bounds, window, _| scroll::reveal(&wheel, bounds, window),
                |_, _, _, _| {},
            )
            .absolute()
            .size_full()
        });
        div()
            .relative()
            .children(reveal)
            .flex()
            .flex_col()
            .gap_1()
            .text_sm()
            .child(self.name.clone())
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_xs().text_color(rgb(theme::NOTICE)).child(error)),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(link(
                        "share-name-ok",
                        "決定",
                        cx.listener(|form, _, _, cx| form.finish(cx)),
                    ))
                    .child(link(
                        "share-name-cancel",
                        "やめる",
                        cx.listener(|_, _, _, cx| cx.emit(Done)),
                    )),
            )
    }
}
