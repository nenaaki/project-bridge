//! リポジトリごとの、ブランチと PR のルールと運用。

use std::collections::HashSet;

use gpui::{App, ClickEvent, Context, Div, SharedString, Window, div, prelude::*, px, rgb};

use crate::cases::{Case, Choice, Plan, Workflow};
use crate::github::rules::RepoRules;
use crate::state::{AppState, Fact, Login};
use crate::ui::theme;
use crate::ui::widgets::chip;

pub struct RulesPanel {
    state: AppState,
    /// 詳細を開いているリポジトリ
    open: HashSet<u64>,
}

impl RulesPanel {
    pub fn new(state: AppState, cx: &mut Context<Self>) -> Self {
        cx.observe(&state.workspace, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&state.github, |_, _, cx| cx.notify()).detach();
        Self {
            state,
            open: HashSet::new(),
        }
    }

    /// 選ばれた値で、リポジトリの運用を変える処理（変わるのはこのアプリの設定だけ）
    fn change<T: 'static>(
        &self,
        repo_id: u64,
        set: impl Fn(&mut Workflow, Option<T>) + Clone + 'static,
    ) -> impl Fn(Option<T>, &mut App) + Clone + 'static {
        let workspace = self.state.workspace.clone();
        move |value, cx| {
            workspace.update(cx, |workspace, cx| {
                let Some(case) = workspace.current_case() else {
                    return;
                };
                let (id, mut workflow) = (case.id, case.workflow(repo_id));
                set(&mut workflow, value);
                workspace.edit(|cases| cases.set_workflow(id, repo_id, workflow), cx);
            })
        }
    }

    /// リポジトリごとの、ブランチと PR のルール。ふだんは 1 行にたたみ、押すと詳細を出す
    fn list(&self, case: &Case, cx: &Context<Self>) -> Div {
        let github = self.state.github.read(cx);
        let checking = matches!(github.login_state(), Login::Checking);
        let mut list = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child("ブランチと PR の運用")
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::MUTED))
                        .child("GitHub のルールが許す範囲で選べます。GitHub の設定は変えません"),
                ),
        );
        for repo in &case.repos {
            let id = repo.id;
            let open = self.open.contains(&id);
            let rules = github.rules_of(id);
            let plan = match rules {
                Some(Some(Ok(rules))) => case.workflow(id).plan(rules),
                _ => None,
            };
            let (summary, color) = summary(rules, plan.as_ref(), checking);
            let header = div()
                .id(("rules", id))
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .text_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::OVER)))
                .child(
                    div()
                        .w(px(14.))
                        .flex_shrink_0()
                        .text_color(rgb(theme::FOCUS))
                        .child(if open { "▼" } else { "▶" }),
                )
                .child(
                    div()
                        .w(px(200.))
                        .flex_shrink_0()
                        .truncate()
                        .child(SharedString::from(repo.full_name.clone())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(rgb(color))
                        .child(SharedString::from(summary)),
                )
                .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                    if !panel.open.remove(&id) {
                        panel.open.insert(id);
                    }
                    cx.notify();
                }));
            let form = plan
                .filter(|_| open)
                .map(|plan| self.workflow_form(id, &plan));
            let details = open.then(|| rules_details(rules.and_then(Option::as_ref)));
            list = list.child(
                div()
                    .rounded_md()
                    .overflow_hidden()
                    .bg(rgb(theme::INPUT))
                    .child(header)
                    .children(form)
                    .children(details),
            );
        }
        list
    }

    /// リポジトリの運用を選ぶ欄。押すとすぐに決まり、既定のものを選ぶと「決めていない」に戻る
    fn workflow_form(&self, repo_id: u64, plan: &Plan) -> Div {
        let problems = plan.problems.iter().map(|problem| {
            div()
                .text_xs()
                .text_color(rgb(theme::NOTICE))
                .child(SharedString::from(format!(
                    "いまのルールに合いません: {problem}"
                )))
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .py_2()
            .child(choice_row(
                "変更の入れ方",
                ("workflow-integration", repo_id),
                &plan.integrations,
                self.change(repo_id, |w, value| w.integration = value),
            ))
            .child(choice_row(
                "マージ先",
                ("workflow-target", repo_id),
                &plan.targets,
                self.change(repo_id, |w, value| w.target = value),
            ))
            .children((!plan.methods.is_empty()).then(|| {
                choice_row(
                    "マージの方法",
                    ("workflow-method", repo_id),
                    &plan.methods,
                    self.change(repo_id, |w, value| w.method = value),
                )
            }))
            .children(problems)
    }
}

impl Render for RulesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.state.workspace.read(cx).current_case() {
            Some(case) => self.list(case, cx),
            None => div(),
        }
    }
}

/// たたんだときに出す 1 行と、その色
fn summary(rules: Option<&Fact<RepoRules>>, plan: Option<&Plan>, checking: bool) -> (String, u32) {
    match rules {
        Some(Some(Ok(rules))) => match plan {
            Some(plan) if plan.problems.is_empty() => (
                format!("運用: {} ・ {}", plan.summary(), rules.summary()),
                theme::TEXT,
            ),
            Some(plan) => (
                format!(
                    "運用がルールに合いません: {} ・ {}",
                    plan.summary(),
                    rules.summary()
                ),
                theme::NOTICE,
            ),
            None => (rules.summary(), theme::TEXT),
        },
        Some(Some(Err(e))) => (format!("取れませんでした: {e}"), theme::NG),
        Some(None) => ("確認しています…".into(), theme::MUTED),
        None if checking => ("確認しています…".into(), theme::MUTED),
        None => ("GitHub にログインすると読めます".into(), theme::MUTED),
    }
}

/// 選ぶ札を並べた 1 行。選べないものは薄く出し、下に理由を書く。
/// `choose` には、既定のものを選んだときは None を渡す
fn choice_row<T: Clone + 'static>(
    label: &'static str,
    (name, repo_id): (&'static str, u64),
    choices: &[Choice<T>],
    choose: impl Fn(Option<T>, &mut App) + Clone + 'static,
) -> Div {
    let mut chips = div().flex().flex_wrap().gap_2();
    let mut reasons: Vec<&str> = Vec::new();
    for (i, choice) in choices.iter().enumerate() {
        let text = if choice.is_default {
            format!("{}（既定）", choice.label)
        } else {
            choice.label.clone()
        };
        let id = SharedString::from(format!("{name}-{repo_id}-{i}"));
        let mut item = chip(id, text, choice.selected);
        if let Some(reason) = &choice.blocked {
            item = item.opacity(0.45).cursor_not_allowed();
            if !reasons.contains(&reason.as_str()) {
                reasons.push(reason);
            }
        } else {
            let value = (!choice.is_default).then(|| choice.value.clone());
            let choose = choose.clone();
            item = item.on_click(move |_, _, cx| choose(value.clone(), cx));
        }
        chips = chips.child(item);
    }
    let reasons = (!reasons.is_empty()).then(|| {
        div()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(SharedString::from(format!(
                "薄いものは選べません: {}",
                reasons.join("、")
            )))
    });
    div()
        .flex()
        .gap_2()
        .child(
            div()
                .w(px(130.))
                .flex_shrink_0()
                .py_1()
                .text_sm()
                .text_color(rgb(theme::MUTED))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(chips)
                .children(reasons),
        )
}

/// ブランチと PR のルールの詳細
fn rules_details(rules: Option<&Result<RepoRules, String>>) -> Div {
    let details = div().flex().flex_col().gap_2().px_3().pb_3().text_xs();
    let groups = match rules {
        Some(Ok(rules)) => rules.details(),
        // 長いエラーは、たたんだ行では切れるので、ここで全部見せる
        Some(Err(e)) => {
            return details
                .text_color(rgb(theme::NG))
                .child(SharedString::from(e.clone()));
        }
        None => return details,
    };
    details.children(groups.into_iter().map(|group| {
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(theme::GITHUB))
                    .child(SharedString::from(group.title)),
            )
            .children(group.rows.into_iter().map(|(label, text)| {
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .w(px(130.))
                            .flex_shrink_0()
                            .text_color(rgb(theme::MUTED))
                            .child(label),
                    )
                    .child(div().flex_1().min_w_0().child(SharedString::from(text)))
            }))
    }))
}
