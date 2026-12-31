//! 案件に足すもの（Backlog のプロジェクト・GitHub の Issue・リポジトリ）を選ぶ欄。

use gpui::{
    Context, Div, Entity, EventEmitter, ScrollHandle, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};

use super::{Done, form_box};
use crate::backlog::Project;
use crate::cases::{Case, ProjectRef, RepoRef, Usage};
use crate::github::auth::Repo;
use crate::state::{AppState, ProjectList, RepoList};
use crate::ui::case::drag::{Item, draggable};
use crate::ui::scroll::{self, SharedWheel};
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::theme;
use crate::ui::widgets::{self, badge, button, chip};

/// 案件に足すもの
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picking {
    /// タスク管理に入れる Backlog のプロジェクト
    Project,
    /// タスク管理に入れる GitHub の Issue
    Issues,
    Repo,
}

/// 押して選んだもの
enum Choice {
    Project(ProjectRef),
    /// Issue を使うリポジトリの ID
    Issues(u64),
    Repo(RepoRef),
}

/// 一覧の行。出せるものがなければ、代わりに出す文と色
type Rows = Result<Vec<Stateful<Div>>, (String, u32)>;

pub struct Picker {
    state: AppState,
    wheel: SharedWheel,
    picking: Picking,
    filter: Entity<TextInput>,
    scroll: ScrollHandle,
}

impl EventEmitter<Done> for Picker {}
/// 行をつかんで動かし始めた
impl EventEmitter<Item> for Picker {}

impl Picker {
    pub fn new(
        state: AppState,
        wheel: SharedWheel,
        picking: Picking,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| TextInput::new("名前で絞り込む", cx));
        cx.subscribe(&filter, |_, _, event, cx| {
            if matches!(event, InputEvent::Cancelled) {
                cx.emit(Done);
            }
            cx.notify();
        })
        .detach();
        cx.observe(&state.workspace, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&state.backlog, |_, _, cx| cx.notify()).detach();
        cx.observe(&state.github, |_, _, cx| cx.notify()).detach();
        let mut picker = Self {
            state,
            wheel,
            picking,
            filter,
            scroll: ScrollHandle::new(),
        };
        picker.start(picking, window, cx);
        picker
    }

    /// `picking` を選び始める。絞り込みは空にする
    fn start(&mut self, picking: Picking, window: &mut Window, cx: &mut Context<Self>) {
        self.picking = picking;
        self.filter
            .update(cx, |input, cx| input.start("", window, cx));
        if picking == Picking::Project {
            self.state.backlog.update(cx, |backlog, cx| {
                if matches!(backlog.projects(), ProjectList::NotLoaded) {
                    backlog.load_projects(cx);
                }
            });
        }
        cx.notify();
    }

    /// 一覧を取り直す
    fn reload(&mut self, cx: &mut Context<Self>) {
        match self.picking {
            Picking::Project => self
                .state
                .backlog
                .update(cx, |backlog, cx| backlog.load_projects(cx)),
            // 案件のリポジトリを並べるだけなので、取り直すものはない
            Picking::Issues => {}
            Picking::Repo => self
                .state
                .github
                .update(cx, |github, cx| github.load_repos(cx)),
        }
    }

    fn choose(&mut self, choice: Choice, cx: &mut Context<Self>) {
        self.state.workspace.update(cx, |workspace, cx| {
            workspace.edit_current(
                |cases, id| match choice {
                    Choice::Project(project) => cases.add_project(id, project),
                    Choice::Issues(repo_id) => cases.add_issues(id, repo_id),
                    Choice::Repo(repo) => cases.add_repo(id, repo),
                },
                cx,
            )
        });
        cx.emit(Done);
    }

    /// 行を、図へドラッグできるようにする
    fn row_drag(row: Stateful<Div>, item: Item, cx: &Context<Self>) -> Stateful<Div> {
        let picker = cx.weak_entity();
        draggable(row, item, false, move |item, _, _, cx| {
            picker.update(cx, |_, cx| cx.emit(item.clone())).ok();
        })
    }

    /// タスク管理に入れるものの種類
    fn kinds(&self, cx: &Context<Self>) -> Div {
        let kinds = [
            ("Backlog のプロジェクト", Picking::Project),
            ("GitHub の Issue", Picking::Issues),
        ];
        let chips = kinds.into_iter().enumerate().map(|(i, (label, kind))| {
            chip(("picker-kind", i), label, self.picking == kind).on_click(cx.listener(
                move |picker, _, window, cx| {
                    picker
                        .state
                        .workspace
                        .update(cx, |workspace, cx| workspace.set_note(None, cx));
                    picker.start(kind, window, cx);
                },
            ))
        });
        div().flex().gap_2().children(chips)
    }

    fn rows(&self, cx: &Context<Self>) -> Rows {
        let Some(case) = self.state.workspace.read(cx).current_case() else {
            return Ok(Vec::new());
        };
        let filter = self.filter.read(cx).value().to_lowercase();
        let words: Vec<String> = filter.split_whitespace().map(str::to_string).collect();
        match self.picking {
            Picking::Project => self.project_rows(case, &words, cx),
            Picking::Issues => Self::issue_rows(case, &words, cx),
            Picking::Repo => self.repo_rows(case, &words, cx),
        }
    }

    /// Backlog のプロジェクトの行。出せるものがなければ、代わりに出す文と色を返す
    fn project_rows(&self, case: &Case, words: &[String], cx: &Context<Self>) -> Rows {
        let spaces = match self.state.backlog.read(cx).projects() {
            ProjectList::NotLoaded | ProjectList::Loading => {
                return Err(("プロジェクトの一覧を取っています…".into(), theme::MUTED));
            }
            ProjectList::Loaded(spaces) if spaces.is_empty() => {
                return Err((
                    "Backlog のスペースが登録されていません。「接続の設定」で登録し、「一覧を更新」を押してください"
                        .into(),
                    theme::NG,
                ));
            }
            ProjectList::Loaded(spaces) => spaces,
        };
        let mut rows = Vec::new();
        for (space, result) in spaces {
            let projects: &[Project] = match result {
                Ok(projects) => projects,
                Err(e) => {
                    rows.push(
                        div()
                            .id(("picker-error", rows.len()))
                            .px_3()
                            .py_1()
                            .text_color(rgb(theme::NG))
                            .child(SharedString::from(format!("{space}: {e}"))),
                    );
                    continue;
                }
            };
            for project in projects {
                let project = ProjectRef {
                    space: space.clone(),
                    id: project.id,
                    key: project.project_key.clone(),
                    name: project.name.clone(),
                    usage: Usage::default(),
                };
                if !matches(words, &[&project.key, &project.name, space]) {
                    continue;
                }
                let added = case.projects.iter().any(|p| p.same(&project));
                let row = picker_row(rows.len())
                    .child(badge(project.key.clone(), theme::BACKLOG))
                    .child(row_text(project.name.clone(), Some(space.clone())))
                    .children(added.then(|| row_note("追加済み".into())));
                let row = Self::row_drag(row, Item::Project(project.clone()), cx);
                rows.push(row.on_click(cx.listener(move |picker, _, _, cx| {
                    picker.choose(Choice::Project(project.clone()), cx)
                })));
            }
        }
        if rows.is_empty() {
            return Err(("合うプロジェクトがありません".into(), theme::MUTED));
        }
        Ok(rows)
    }

    /// Issue をタスク管理に使えるリポジトリ（案件に入っているもの）
    fn issue_rows(case: &Case, words: &[String], cx: &Context<Self>) -> Rows {
        if case.repos.is_empty() {
            return Err((
                "先に、GitHub の列でリポジトリを追加してください".into(),
                theme::NOTICE,
            ));
        }
        let mut rows = Vec::new();
        for repo in &case.repos {
            if !matches(words, &[&repo.full_name]) {
                continue;
            }
            let (id, added) = (repo.id, case.issues.contains(&repo.id));
            rows.push(
                picker_row(rows.len())
                    .child(row_text(repo.full_name.clone(), None))
                    .children(added.then(|| row_note("追加済み".into())))
                    .on_click(
                        cx.listener(move |picker, _, _, cx| picker.choose(Choice::Issues(id), cx)),
                    ),
            );
        }
        if rows.is_empty() {
            return Err(("合うリポジトリがありません".into(), theme::MUTED));
        }
        Ok(rows)
    }

    /// GitHub のリポジトリの行
    fn repo_rows(&self, case: &Case, words: &[String], cx: &Context<Self>) -> Rows {
        let repos: &[Repo] = match self.state.github.read(cx).repos() {
            RepoList::NotLoaded => {
                return Err((
                    "GitHub にログインしていません。「接続の設定」でログインしてください".into(),
                    theme::NG,
                ));
            }
            RepoList::Loading => {
                return Err(("リポジトリの一覧を取っています…".into(), theme::MUTED));
            }
            RepoList::Failed(e) => return Err((e.clone(), theme::NG)),
            RepoList::Loaded(repos) => repos,
        };
        let cases = self.state.workspace.read(cx).cases();
        let mut rows = Vec::new();
        for repo in repos {
            let description = repo.description.clone().unwrap_or_default();
            if !matches(words, &[&repo.full_name, &description]) {
                continue;
            }
            let note = cases.case_of(repo.id).map(|owner| {
                if owner.id == case.id {
                    "追加済み".to_string()
                } else {
                    format!("「{}」から移します", owner.name)
                }
            });
            let row = picker_row(rows.len())
                .child(row_text(repo.full_name.clone(), repo.description.clone()))
                .children(note.map(row_note))
                .child(badge(
                    if repo.in_org { "組織" } else { "個人" },
                    theme::MUTED,
                ))
                .child(badge(repo.permission.label(), theme::MUTED))
                .child(if repo.private {
                    badge("非公開", theme::FOCUS)
                } else {
                    badge("公開", theme::OK)
                });
            let target = RepoRef {
                id: repo.id,
                full_name: repo.full_name.clone(),
            };
            let row = Self::row_drag(row, Item::Repo(target.clone()), cx);
            rows.push(row.on_click(cx.listener(move |picker, _, _, cx| {
                picker.choose(Choice::Repo(target.clone()), cx)
            })));
        }
        if rows.is_empty() {
            return Err(("合うリポジトリがありません".into(), theme::MUTED));
        }
        Ok(rows)
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cx: &Context<Self> = cx;
        let title = match self.picking {
            Picking::Project => {
                "追加する Backlog のプロジェクトを、押すか、下の図へドラッグしてください"
            }
            Picking::Issues => "Issue でタスクを管理する、案件のリポジトリを押してください",
            Picking::Repo => "追加する GitHub のリポジトリを、押すか、下の図へドラッグしてください",
        };
        let reload = (self.picking != Picking::Issues).then(|| {
            button(
                "picker-reload",
                "一覧を更新",
                cx.listener(|picker, _, _, cx| picker.reload(cx)),
            )
        });
        let picker = form_box()
            .children((self.picking != Picking::Repo).then(|| self.kinds(cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(title))
                    .children(reload)
                    .child(button(
                        "picker-cancel",
                        "やめる",
                        cx.listener(|_, _, _, cx| cx.emit(Done)),
                    )),
            )
            .child(self.filter.clone());
        match self.rows(cx) {
            Err((text, color)) => picker.child(widgets::text(text, color)),
            Ok(rows) => picker.child(
                div()
                    .id("picker")
                    .flex()
                    .flex_col()
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(scroll::list_scrolled("picker", &self.scroll, &self.wheel))
                    .rounded_md()
                    .bg(rgb(theme::INPUT))
                    .children(rows),
            ),
        }
    }
}

fn picker_row(index: usize) -> Stateful<Div> {
    div()
        .id(("picker-row", index))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::PANEL)))
}

fn row_text(title: String, detail: Option<String>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .child(div().truncate().child(SharedString::from(title)))
        .children(detail.map(|detail| {
            div()
                .truncate()
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child(SharedString::from(detail))
        }))
}

fn row_note(text: String) -> Div {
    div()
        .flex_shrink_0()
        .text_xs()
        .text_color(rgb(theme::NOTICE))
        .child(SharedString::from(text))
}

/// 絞り込みの語（小文字）が、どれも `texts` のどれかに入っているか
fn matches(words: &[String], texts: &[&str]) -> bool {
    let texts: Vec<String> = texts.iter().map(|t| t.to_lowercase()).collect();
    words
        .iter()
        .all(|word| texts.iter().any(|text| text.contains(word)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_by_all_words() {
        let words =
            |text: &str| -> Vec<String> { text.split_whitespace().map(str::to_string).collect() };
        let texts = ["example/Shop-App", "販売システム"];
        assert!(matches(&words(""), &texts));
        assert!(matches(&words("shop 販売"), &texts));
        assert!(!matches(&words("shop 在庫"), &texts));
    }
}
