//! 作業場所から起動するもの（Claude Code・エディタ）の欄。

use gpui::{Context, Div, Entity, SharedString, Window, div, prelude::*, px};

use super::editor_form::{Done, EditorForm};
use super::section;
use crate::launch::{ClaudeIn, Editor};
use crate::state::LaunchState;
use crate::ui::theme;
use crate::ui::widgets::{ask, chip, link, text};

pub struct LaunchSection {
    state: Entity<LaunchState>,
    /// エディタを足すか変えている欄
    form: Option<Entity<EditorForm>>,
}

impl LaunchSection {
    pub fn new(state: Entity<LaunchState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self { state, form: None }
    }

    fn open_form(&mut self, editor: Option<&Editor>, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| EditorForm::new(self.state.clone(), editor, window, cx));
        cx.subscribe(&form, |section, _, _: &Done, cx| {
            section.form = None;
            cx.notify();
        })
        .detach();
        self.form = Some(form);
        cx.notify();
    }

    /// エディタ 1 つの行。名前を押すと、それを使う
    fn editor_row(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let state = self.state.read(cx);
        let id = |what: &str| SharedString::from(format!("editor-{what}-{}", editor.name));
        let (chosen, changed, removed) = (editor.name.clone(), editor.clone(), editor.name.clone());
        let commands = editor.commands().map(|(label, command)| {
            if state.has(command) {
                text(format!("{label}: {command}"), theme::MUTED)
            } else {
                text(
                    format!("{label}: {command}（見つかりません）"),
                    theme::NOTICE,
                )
            }
        });
        let name = chip(
            id("use"),
            editor.name.clone(),
            state.editor().is_some_and(|e| e.name == editor.name),
        )
        .on_click(ask(&self.state, move |state, cx| {
            state.choose_editor(&chosen, cx)
        }));
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(150.)).flex_shrink_0().flex().child(name))
            .child(div().flex_1().min_w_0().text_xs().children(commands))
            .child(link(
                id("change"),
                "変える",
                cx.listener(move |section, _, window, cx| {
                    section.open_form(Some(&changed), window, cx)
                }),
            ))
            .child(link(
                id("remove"),
                "外す",
                ask(&self.state, move |state, cx| {
                    state.remove_editor(&removed, cx)
                }),
            ))
    }
}

impl Render for LaunchSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let claude = ClaudeIn::ALL.map(|choice| {
            chip(choice.name(), choice.name(), state.claude_in() == choice)
                .on_click(ask(&self.state, move |state, cx| {
                    state.set_claude_in(choice, cx)
                }))
        });
        let missing = !state.settings().missing_presets().is_empty();
        let restore = missing.then(|| {
            link(
                "restore-editors",
                "最初からあったものを戻す",
                ask(&self.state, |state, cx| state.restore_presets(cx)),
            )
        });
        let add = link(
            "add-editor",
            "＋ エディタ",
            cx.listener(|section, _, window, cx| section.open_form(None, window, cx)),
        );
        let editors = state.settings().editors.iter();
        let error = state.error().cloned();
        let ok = error.is_some().then_some(false);
        let note = "案件の画面の、作業場所の箱から起動します。";
        section("作業場所から起動するもの", error.unwrap_or(note.into()), ok)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(150.))
                            .flex_shrink_0()
                            .text_sm()
                            .child("Claude Code"),
                    )
                    .children(claude),
            )
            .child(
                text(
                    "WSL の作業場所では、Claude Code はいつもターミナルで始めます。",
                    theme::MUTED,
                )
                .text_xs(),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_sm().child("エディタ（名前を押して選ぶ）"))
                    .child(add)
                    .children(restore),
            )
            .children(editors.map(|editor| self.editor_row(editor, cx)))
            .children(self.form.clone())
    }
}
