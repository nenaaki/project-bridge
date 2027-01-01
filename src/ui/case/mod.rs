//! 案件の画面。上で案件を選び、開いている欄・つながりの図・ルールを並べる。

mod drag;
mod forms;
mod map;
mod rules;
mod schedules;

use gpui::{Context, Div, Entity, SharedString, Window, div, prelude::*, px, rgb};

use super::scroll::SharedWheel;
use super::theme;
use super::widgets::{self, ask, button, link};
use crate::cases::Case;
use crate::state::AppState;
use drag::{Dragged, Item};
use forms::{CaseForms, OpenForm};
use map::CaseMap;
use rules::RulesPanel;
use schedules::SchedulePanel;

pub struct CaseView {
    state: AppState,
    forms: Entity<CaseForms>,
    map: Entity<CaseMap>,
    rules: Entity<RulesPanel>,
    schedules: Entity<SchedulePanel>,
}

impl CaseView {
    pub fn new(state: AppState, wheel: SharedWheel, cx: &mut Context<Self>) -> Self {
        let forms = cx.new(|cx| CaseForms::new(state.clone(), wheel, cx));
        cx.observe(&state.workspace, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&forms, |_, _, cx| cx.notify()).detach();
        Self {
            map: cx.new(|cx| CaseMap::new(state.clone(), forms.clone(), cx)),
            rules: cx.new(|cx| RulesPanel::new(state.clone(), cx)),
            schedules: cx.new(|cx| SchedulePanel::new(state.clone(), cx)),
            forms,
            state,
        }
    }

    fn select_case(&mut self, id: u64, cx: &mut Context<Self>) {
        self.forms.update(cx, |forms, cx| forms.close(cx));
        self.state
            .workspace
            .update(cx, |workspace, cx| workspace.select(id, cx));
    }

    /// 案件を足し、そのまま名前を付けてもらう
    fn add_case(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forms.update(cx, |forms, cx| forms.close(cx));
        let workspace = &self.state.workspace;
        if workspace.update(cx, |workspace, cx| workspace.add_case(cx)) {
            self.forms
                .update(cx, |forms, cx| forms.start_rename(window, cx));
        }
    }

    /// 案件のタブの上で放した。リポジトリだけを、その案件へ移す
    fn dropped_on_case(&mut self, dragged: &Dragged, id: u64, cx: &mut Context<Self>) {
        let Item::Repo(repo) = &dragged.item else {
            return;
        };
        self.state.workspace.update(cx, |workspace, cx| {
            let owner = workspace.cases().case_of(repo.id);
            if owner.is_none_or(|case| case.id != id) {
                workspace.edit(|cases| cases.add_repo(id, repo.clone()), cx);
            }
        });
    }

    /// 案件を選ぶところ
    fn tabs(&self, cx: &Context<Self>) -> Div {
        let workspace = self.state.workspace.read(cx);
        let current = workspace.current_case().map(|c| c.id);
        let tabs = workspace
            .cases()
            .iter()
            .map(|case| self.tab(case, current == Some(case.id), cx));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(tabs)
            .child(button(
                "case-add",
                "案件を追加",
                cx.listener(|view, _, window, cx| view.add_case(window, cx)),
            ))
    }

    fn tab(&self, case: &Case, selected: bool, cx: &Context<Self>) -> impl IntoElement {
        let id = case.id;
        let (border, background, color) = if selected {
            (theme::BUTTON, theme::PANEL, theme::TEXT)
        } else {
            (theme::PANEL, theme::INPUT, theme::MUTED)
        };
        div()
            .id(("case-tab", id))
            .max_w(px(260.))
            .truncate()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(background))
            .text_color(rgb(color))
            .cursor_pointer()
            .child(SharedString::from(case.name.clone()))
            .drag_over::<Dragged>(move |style, dragged, _, _| {
                if !selected && matches!(dragged.item, Item::Repo(_)) {
                    style.bg(rgb(theme::OVER))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |view, dragged: &Dragged, _, cx| {
                view.dropped_on_case(dragged, id, cx)
            }))
            .on_click(cx.listener(move |view, _, _, cx| view.select_case(id, cx)))
    }

    /// 案件の名前と、案件そのものへの操作
    fn header(&self, case: &Case, cx: &Context<Self>) -> Div {
        let header = div().flex().items_center().gap_2();
        let forms = &self.forms;
        match forms.read(cx).open() {
            OpenForm::Renaming(input) => header
                .child(div().flex_1().min_w_0().child(input.clone()))
                .child(button(
                    "case-rename-ok",
                    "決定",
                    ask(forms, |forms, cx| forms.finish_rename(cx)),
                ))
                .child(button(
                    "case-rename-cancel",
                    "やめる",
                    ask(forms, |forms, cx| forms.dismiss(cx)),
                )),
            OpenForm::Deleting => header
                .child(div().flex_1().min_w_0().child(format!(
                    "「{}」をこのアプリから消しますか？（リポジトリ・フォルダ・Backlog には触れません）",
                    case.name
                )))
                .child(button(
                    "case-delete-ok",
                    "消す",
                    ask(forms, |forms, cx| forms.delete_case(cx)),
                ))
                .child(button(
                    "case-delete-cancel",
                    "やめる",
                    ask(forms, |forms, cx| forms.dismiss(cx)),
                )),
            _ => header
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_lg()
                        .child(SharedString::from(case.name.clone())),
                )
                .child(link(
                    "case-recheck",
                    "再確認",
                    cx.listener(|view, _, _, cx| view.state.recheck_case(cx)),
                ))
                .child(link(
                    "case-rename",
                    "名前を変える",
                    cx.listener(|view, _, window, cx| {
                        view.forms
                            .update(cx, |forms, cx| forms.start_rename(window, cx))
                    }),
                ))
                .child(link(
                    "case-delete",
                    "案件を消す",
                    ask(forms, |forms, cx| forms.ask_delete(cx)),
                )),
        }
    }
}

impl Render for CaseView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cx: &Context<Self> = cx;
        let workspace = self.state.workspace.read(cx);
        let note = workspace
            .note()
            .map(|note| widgets::text(note.clone(), theme::NOTICE));
        let screen = div().flex().flex_col().gap_4().child(self.tabs(cx));
        let Some(case) = workspace.current_case() else {
            return screen.children(note).child(widgets::text(
                "案件がありません。「案件を追加」で作り、Backlog のプロジェクトとリポジトリを入れてください",
                theme::MUTED,
            ));
        };
        screen.child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .rounded_lg()
                .bg(rgb(theme::PANEL))
                .child(self.header(case, cx))
                .children(note)
                .children(self.forms.read(cx).panel(cx))
                .child(self.map.clone())
                .children((!case.repos.is_empty()).then(|| self.rules.clone()))
                .child(self.schedules.clone()),
        )
    }
}
