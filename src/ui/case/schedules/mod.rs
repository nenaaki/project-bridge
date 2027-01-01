//! 案件の、定時に実行するプロンプトの一覧と履歴。

mod form;

use std::collections::HashSet;

use gpui::{ClickEvent, Context, Div, Entity, SharedString, Window, div, prelude::*, px, rgb};

use crate::schedule::clock::Minute;
use crate::schedule::{Outcome, Record, Schedule};
use crate::state::{AppState, ScheduleState};
use crate::ui::theme;
use crate::ui::widgets::{ask, button, link, text};
use form::{Done, ScheduleForm, places};

pub struct SchedulePanel {
    state: AppState,
    /// 開いている、足すか変える欄
    form: Option<Entity<ScheduleForm>>,
    /// 詳細を開いている予定
    open: HashSet<u64>,
    /// 中身を開いている履歴
    record: Option<u64>,
    /// 消してよいかを確かめている予定
    deleting: Option<u64>,
}

impl SchedulePanel {
    pub fn new(state: AppState, cx: &mut Context<Self>) -> Self {
        cx.observe(&state.workspace, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&state.schedules, |_, _, cx| cx.notify())
            .detach();
        Self {
            state,
            form: None,
            open: HashSet::new(),
            record: None,
            deleting: None,
        }
    }

    fn edit(&mut self, case_id: u64, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let schedules = self.state.schedules.read(cx);
        let schedule = id.and_then(|id| schedules.of_case(case_id).find(|s| s.id == id).cloned());
        let state = self.state.clone();
        let form = cx.new(|cx| ScheduleForm::new(state, case_id, schedule.as_ref(), window, cx));
        cx.subscribe(&form, |panel, _, _: &Done, cx| {
            panel.form = None;
            cx.notify();
        })
        .detach();
        self.form = Some(form);
        cx.notify();
    }

    fn toggle(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
        cx.notify();
    }

    fn row(&self, schedule: &Schedule, state: &ScheduleState, cx: &Context<Self>) -> Div {
        let id = schedule.id;
        let open = self.open.contains(&id);
        let (status, color) = status(schedule, state);
        let header = div()
            .id(("schedule", id))
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .text_sm()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::OVER)))
            .child(
                text(if open { "▼" } else { "▶" }, theme::FOCUS)
                    .w(px(14.))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .w(px(200.))
                    .flex_shrink_0()
                    .truncate()
                    .child(SharedString::from(schedule.plan.name.clone())),
            )
            .child(text(schedule.plan.when(), theme::TEXT).flex_shrink_0())
            .child(text(status, color).flex_1().min_w_0().truncate().text_xs())
            .on_click(cx.listener(move |panel, _, _, cx| panel.toggle(id, cx)));
        div()
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(theme::INPUT))
            .child(header)
            .children(open.then(|| self.details(schedule, state, cx)))
    }

    fn details(&self, schedule: &Schedule, state: &ScheduleState, cx: &Context<Self>) -> Div {
        let id = schedule.id;
        let plan = &schedule.plan;
        let records = state.history().of(id);
        let records: Vec<Div> = records.map(|record| self.record(record, cx)).collect();
        let empty = records
            .is_empty()
            .then(|| text("まだ実行していません", theme::MUTED).text_xs());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .pb_3()
            .child(text(plan.location.label(), theme::MUTED).text_xs())
            .child(
                div()
                    .text_sm()
                    .child(SharedString::from(plan.prompt.clone())),
            )
            .child(self.actions(schedule, state, cx))
            .child(text("履歴", theme::MUTED).text_sm())
            .children(empty)
            .children(records)
    }

    fn actions(&self, schedule: &Schedule, state: &ScheduleState, cx: &Context<Self>) -> Div {
        let (id, case_id, enabled) = (schedule.id, schedule.case_id, schedule.enabled);
        let schedules = &self.state.schedules;
        let row = div().flex().items_center().gap_3();
        if self.deleting == Some(id) {
            return row
                .child(text("この予定を、履歴ごと消しますか？", theme::NOTICE).text_sm())
                .child(button(
                    ("schedule-delete-ok", id),
                    "消す",
                    cx.listener(move |panel, event: &ClickEvent, _, cx| {
                        // 「消す」を 2 度押しすると、同じ位置に出るこのボタンまで押してしまう
                        if event.click_count() > 1 {
                            return;
                        }
                        panel.deleting = None;
                        // 変えている途中のものが残ると、消した予定に保存しようとする
                        panel.form = None;
                        panel
                            .state
                            .schedules
                            .update(cx, |state, cx| state.remove(id, cx));
                    }),
                ))
                .child(button(
                    ("schedule-delete-cancel", id),
                    "やめる",
                    cx.listener(|panel, _, _, cx| {
                        panel.deleting = None;
                        cx.notify();
                    }),
                ));
        }
        let busy = state.is_running(id) || state.is_waiting(id);
        let run = if busy {
            link(
                ("schedule-stop", id),
                "実行を止める",
                ask(schedules, move |state, cx| state.stop(id, cx)),
            )
        } else {
            link(
                ("schedule-run", id),
                "今すぐ実行",
                ask(schedules, move |state, cx| state.run_now(id, cx)),
            )
        };
        row.child(run)
            .child(link(
                ("schedule-enable", id),
                if enabled {
                    "予定を止める"
                } else {
                    "予定を再開する"
                },
                ask(schedules, move |state, cx| state.enable(id, !enabled, cx)),
            ))
            .child(link(
                ("schedule-edit", id),
                "変える",
                cx.listener(move |panel, _, window, cx| panel.edit(case_id, Some(id), window, cx)),
            ))
            .child(link(
                ("schedule-delete", id),
                "消す",
                cx.listener(move |panel, _, _, cx| {
                    panel.deleting = Some(id);
                    cx.notify();
                }),
            ))
    }

    fn record(&self, record: &Record, cx: &Context<Self>) -> Div {
        let id = record.id;
        let open = self.record == Some(id);
        let (label, color) = match record.outcome {
            Outcome::Running => ("実行中", theme::FOCUS),
            Outcome::Done => ("完了", theme::OK),
            Outcome::Failed => ("失敗", theme::NG),
            Outcome::Stopped => ("止めた", theme::NOTICE),
            Outcome::Skipped => ("実行せず", theme::NOTICE),
        };
        let first = record.text.lines().next().unwrap_or_default().to_string();
        let header = div()
            .id(("schedule-record", id))
            .flex()
            .gap_2()
            .text_xs()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::OVER)))
            .child(text(record.at.label(), theme::MUTED).flex_shrink_0())
            .child(text(label, color).w(px(56.)).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .children((!open).then(|| SharedString::from(first))),
            )
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.record = (panel.record != Some(id)).then_some(id);
                cx.notify();
            }));
        let session = record.session.as_ref().map(|session| {
            let command = format!("claude --resume {session}");
            let copied = command.clone();
            div()
                .flex()
                .gap_2()
                .text_xs()
                .child(text(format!("続きは、作業場所で {command}"), theme::MUTED))
                .child(link(
                    SharedString::from(format!("schedule-copy-{session}")),
                    "コピー",
                    move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()))
                    },
                ))
        });
        let body = open.then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(rgb(theme::PANEL))
                .child(
                    div()
                        .text_sm()
                        .child(SharedString::from(record.text.clone())),
                )
                .children(session)
        });
        div().flex().flex_col().gap_1().child(header).children(body)
    }
}

/// 一覧に出す、いまの様子
fn status(schedule: &Schedule, state: &ScheduleState) -> (String, u32) {
    let id = schedule.id;
    if state.is_running(id) {
        return ("実行中…".into(), theme::FOCUS);
    }
    if state.is_waiting(id) {
        return ("ほかの実行が終わるのを待っています".into(), theme::FOCUS);
    }
    let next = match schedule
        .plan
        .next(Minute::now())
        .filter(|_| schedule.enabled)
    {
        Some(at) => format!("次は {}", at.label()),
        None => "予定を止めています".into(),
    };
    match state.history().of(id).next().map(|record| record.outcome) {
        Some(Outcome::Failed) => (format!("{next} ・ 前回は失敗"), theme::NG),
        Some(Outcome::Skipped) => (format!("{next} ・ 前回は実行せず"), theme::NOTICE),
        _ => (next, theme::MUTED),
    }
}

impl Render for SchedulePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cx: &Context<Self> = cx;
        let Some(case_id) = self.state.workspace.read(cx).current_case().map(|c| c.id) else {
            return div();
        };
        let state = self.state.schedules.read(cx);
        let form = self
            .form
            .as_ref()
            .filter(|form| form.read(cx).case_id == case_id);
        let has_place = !places(&self.state, case_id, cx).is_empty();
        let add = (form.is_none() && has_place && !state.is_broken()).then(|| {
            link(
                "schedule-add",
                "予定を追加",
                cx.listener(move |panel, _, window, cx| panel.edit(case_id, None, window, cx)),
            )
        });
        let note = if has_place {
            "このアプリが動いている間だけ、時刻になると作業場所で Claude Code を実行します"
        } else {
            "リポジトリに作業場所を登録すると、決まった時刻に Claude Code を実行できます"
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("定時実行")
                    .child(text(note, theme::MUTED).text_xs().flex_1().min_w_0())
                    .children(add),
            )
            .children(state.error().map(|e| text(e.clone(), theme::NG).text_sm()))
            .children(form.cloned())
            .children(state.of_case(case_id).map(|s| self.row(s, state, cx)))
    }
}
