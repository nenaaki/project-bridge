//! Backlog のプロジェクトの使い方を変える欄。「決定」を押すまでは保存しない。

use gpui::{App, Context, Entity, EventEmitter, Window, div, prelude::*, px, rgb};

use super::{Done, form_box, form_title};
use crate::cases::{Audience, ProjectRef, Purpose, Usage};
use crate::state::Workspace;
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::theme;
use crate::ui::widgets::{button, chip};

pub struct UsageForm {
    workspace: Entity<Workspace>,
    project: ProjectRef,
    /// 変えている途中のもの（メモは `note` にある）
    usage: Usage,
    note: Entity<TextInput>,
}

impl EventEmitter<Done> for UsageForm {}

impl UsageForm {
    pub fn new(
        workspace: Entity<Workspace>,
        project: ProjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let note = cx.new(|cx| TextInput::new("メモ（例: 仕様の質問はここに集める）", cx));
        note.update(cx, |input, cx| input.start(&project.usage.note, window, cx));
        cx.subscribe(&note, |form, _, event, cx| match event {
            InputEvent::Changed => {}
            InputEvent::Submitted => form.finish(cx),
            InputEvent::Cancelled => cx.emit(Done),
        })
        .detach();
        Self {
            workspace,
            usage: project.usage.clone(),
            project,
            note,
        }
    }

    pub fn is_in_case(&self, cx: &App) -> bool {
        let case = self.workspace.read(cx).current_case();
        case.is_some_and(|case| case.projects.iter().any(|p| p.same(&self.project)))
    }

    fn change(&mut self, change: impl FnOnce(&mut Usage), cx: &mut Context<Self>) {
        change(&mut self.usage);
        cx.notify();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let mut usage = self.usage.clone();
        usage.note = self.note.read(cx).value().trim().to_string();
        self.workspace.update(cx, |workspace, cx| {
            workspace.edit_current(|cases, id| cases.set_usage(id, &self.project, usage), cx)
        });
        cx.emit(Done);
    }
}

impl Render for UsageForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = |label: &'static str| {
            div().flex().flex_wrap().items_center().gap_2().child(
                div()
                    .w(px(130.))
                    .flex_shrink_0()
                    .text_sm()
                    .text_color(rgb(theme::MUTED))
                    .child(label),
            )
        };
        let mut purposes = row("用途（複数可）");
        for (i, purpose) in Purpose::ALL.into_iter().enumerate() {
            let on = self.usage.purposes.contains(&purpose);
            purposes = purposes.child(chip(("usage-purpose", i), purpose.label(), on).on_click(
                cx.listener(move |form, _, _, cx| form.change(|usage| usage.toggle(purpose), cx)),
            ));
        }
        let mut audience = row("閲覧範囲");
        let choices = Audience::ALL.map(Some).into_iter().chain([None]);
        for (i, value) in choices.enumerate() {
            let label = value.map_or("未設定", Audience::label);
            audience = audience.child(
                chip(("usage-audience", i), label, self.usage.audience == value).on_click(
                    cx.listener(move |form, _, _, cx| {
                        form.change(|usage| usage.audience = value, cx)
                    }),
                ),
            );
        }
        let mut ai_write = row("AI の書き込み");
        let choices = [(Some(true), "可"), (Some(false), "不可"), (None, "未設定")];
        for (i, (value, label)) in choices.into_iter().enumerate() {
            ai_write = ai_write.child(
                chip(("usage-ai-write", i), label, self.usage.ai_write == value).on_click(
                    cx.listener(move |form, _, _, cx| {
                        form.change(|usage| usage.ai_write = value, cx)
                    }),
                ),
            );
        }
        let project = &self.project;
        form_box()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(form_title(format!(
                        "{} {}（{}）の使い方",
                        project.key, project.name, project.space
                    )))
                    .child(button(
                        "usage-ok",
                        "決定",
                        cx.listener(|form, _, _, cx| form.finish(cx)),
                    ))
                    .child(button(
                        "usage-cancel",
                        "やめる",
                        cx.listener(|_, _, _, cx| cx.emit(Done)),
                    )),
            )
            .child(purposes)
            .child(audience)
            .child(ai_write)
            .child(self.note.clone())
    }
}
