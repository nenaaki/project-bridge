//! リポジトリの作業報告のもとにするものを選ぶ欄。押すとすぐに決まる。

use gpui::{App, Context, Entity, EventEmitter, Window, div, prelude::*};

use super::{Done, form_box, form_title};
use crate::cases::{Case, RepoRef, ReportBasis};
use crate::state::Workspace;
use crate::ui::widgets::{button, chip};

pub struct ReportForm {
    workspace: Entity<Workspace>,
    repo_id: u64,
}

impl EventEmitter<Done> for ReportForm {}

impl ReportForm {
    pub fn new(workspace: Entity<Workspace>, repo_id: u64) -> Self {
        Self { workspace, repo_id }
    }

    /// いまの案件と、その中のリポジトリ
    fn target<'a>(&self, cx: &'a App) -> Option<(&'a Case, &'a RepoRef)> {
        let case = self.workspace.read(cx).current_case()?;
        let repo = case.repos.iter().find(|r| r.id == self.repo_id)?;
        Some((case, repo))
    }

    pub fn is_in_case(&self, cx: &App) -> bool {
        self.target(cx).is_some()
    }

    fn choose(&mut self, basis: Option<ReportBasis>, cx: &mut Context<Self>) {
        let repo_id = self.repo_id;
        self.workspace.update(cx, |workspace, cx| {
            workspace.edit_current(|cases, id| cases.set_report(id, repo_id, basis), cx)
        });
        cx.emit(Done);
    }
}

impl Render for ReportForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((case, repo)) = self.target(cx) else {
            return div();
        };
        let current = case.report_basis(repo.id);
        let backlogs = case.projects.iter().map(|p| {
            (
                format!("{} {}", p.key, p.name),
                Some(ReportBasis::backlog(p)),
            )
        });
        let others = [
            (
                "GitHub の Issue".to_string(),
                Some(ReportBasis::GithubIssues),
            ),
            ("未設定".to_string(), None),
        ];
        let choices = backlogs.chain(others).enumerate();
        let chips = choices.map(|(i, (label, basis))| {
            chip(("report-basis", i), label, basis.as_ref() == current)
                .on_click(cx.listener(move |form, _, _, cx| form.choose(basis.clone(), cx)))
        });
        form_box()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(form_title(format!(
                        "{} の作業報告は、何をもとにしますか？",
                        repo.full_name
                    )))
                    .child(button(
                        "report-cancel",
                        "やめる",
                        cx.listener(|_, _, _, cx| cx.emit(Done)),
                    )),
            )
            .child(div().flex().flex_wrap().gap_2().children(chips))
    }
}
