//! 案件の画面。上で案件を選び、Backlog・GitHub・この PC のつながりを図で示す。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    App, Bounds, Canvas, ClickEvent, Context, CursorStyle, Div, ElementId, ExternalPaths,
    MouseMoveEvent, PathBuilder, PathPromptOptions, Pixels, Point, SharedString, Stateful, Window,
    canvas, div, point, prelude::*, px, rgb,
};

use crate::backlog::{self, Project};
use crate::case_drag::{DragLabel, Dragged, Item};
use crate::case_map::{self, BOX_HEIGHT, COLUMN_GAP, Curve, Motion, Position};
use crate::cases::{self, Case, Cases, Link, ProjectRef, RepoRef, ReportBasis};
use crate::claude_clients::Place;
use crate::github_auth::Repo;
use crate::github_issues::IssueFacts;
use crate::github_rules::RepoRules;
use crate::knowledge::Sources;
use crate::local_repos::{LocalStatus, Location};
use crate::project_usage::{Audience, Purpose, Usage};
use crate::text_input::InputEvent;
use crate::workflow::{Choice, Plan, Workflow};
use crate::{
    COLOR_BUTTON, COLOR_FOCUS, COLOR_INPUT, COLOR_LINK, COLOR_MUTED, COLOR_NG, COLOR_OK,
    COLOR_PANEL, COLOR_TEXT, GithubState, LocalInfo, MainView, ProjectList, RepoList, badge,
    button, button_with_window, client_color,
};

/// 箱の枠の色（どの列のものかを示す）
const COLOR_BACKLOG: u32 = 0x9b8cf0;
const COLOR_GITHUB: u32 = 0x3fb99a;
const COLOR_PC: u32 = 0x80848e;
const COLOR_LINE: u32 = 0x80848e;
/// つなげられる箱と、いま落とせる箱の地の色
const COLOR_TARGET: u32 = 0x1d3346;
const COLOR_OVER: u32 = 0x2b5173;
/// 線を選べる、線からの距離
const LINE_REACH: f32 = 8.;
/// 箱の上端から、共有フォルダの線を出す高さ（作業場所の線と重ならないように下げる）
const SHARE_LINE_Y: f32 = BOX_HEIGHT - 14.;
/// 箱の左右の余白と枠（合計）
const BOX_PADDING: f32 = 26.;
/// バッジの文字の幅（全角・半角 1 文字）・左右の余白と枠・間・1 行分の高さ
const BADGE_CHAR: f32 = 12.;
const BADGE_ASCII: f32 = 8.;
const BADGE_PADDING: f32 = 18.;
const BADGE_GAP: f32 = 4.;
const BADGE_ROW: f32 = 26.;
/// 図の幅の下限（これより狭いウィンドウでは、右側が切れる）
const MIN_MAP_WIDTH: f32 = 620.;
/// 画面の端から図までの余白（左右の合計）
const MAP_MARGIN: f32 = 80.;

/// 案件に足すものを選んでいるか
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picking {
    /// タスク管理に入れる Backlog のプロジェクト
    Project,
    /// タスク管理に入れる GitHub の Issue
    Issues,
    Repo,
}

/// Backlog のプロジェクトの使い方を、変えている途中のもの（メモは `note_input` にある）
pub struct UsageForm {
    project: ProjectRef,
    usage: Usage,
}

/// 案件の画面の状態
#[derive(Default)]
pub struct CaseScreen {
    pub selected: Option<u64>,
    pub picking: Option<Picking>,
    /// 使い方を変えている Backlog のプロジェクト
    pub usage_form: Option<UsageForm>,
    /// 作業報告のもとにするものを選んでいるリポジトリ
    pub reporting: Option<u64>,
    /// ブランチと PR のルールの詳細を開いているリポジトリ
    open_rules: HashSet<u64>,
    /// 名前を変えている
    pub renaming: bool,
    /// 削除してよいかを確かめている
    pub deleting: bool,
    /// 注意（保存できなかった、フォルダを加えられなかったなど）
    pub note: Option<String>,
    /// ドラッグしているもの
    pub dragging: Option<Item>,
    /// 押して選んだ、つなぐ元の箱
    pub connecting: Option<Item>,
    /// 押して選んだ線
    pub selected_link: Option<Link>,
    /// マウスの下にある線
    hovered_link: Option<Link>,
    /// 図の左上の、ウィンドウの中での位置（マウスの位置から線を探すため）
    map_origin: Rc<Cell<Point<Pixels>>>,
    /// ドラッグしている図の箱の左上（選ぶ欄からのドラッグなら None）
    drag_start: Rc<Cell<Option<Position>>>,
    /// 並べ直したときの箱の動き
    motion: Rc<RefCell<Motion>>,
}

/// 図の線。利用者がつないだものだけが `link` を持ち、選んで外せる
#[derive(Clone)]
struct MapLine {
    curve: Curve,
    dashed: bool,
    link: Option<Link>,
}

/// 図の箱 1 つに出すもの
struct Card {
    title: String,
    /// 題がパスか（長いときに、末尾のフォルダ名が残るよう先頭を省く）
    is_path: bool,
    detail: String,
    detail_color: u32,
    border: u32,
    /// 文字と色
    badges: Vec<(SharedString, u32)>,
    links: Vec<Stateful<Div>>,
}

impl MainView {
    /// いま出している案件（選んでいなければ先頭）
    pub fn current_case(&self) -> Option<&Case> {
        self.screen
            .selected
            .and_then(|id| self.cases.get(id))
            .or_else(|| self.cases.iter().next())
    }

    /// 設定を読めていないときは、元のファイルを上書きしないよう変更を断る
    pub fn refuse_when_broken(&mut self, cx: &mut Context<Self>) -> bool {
        if self.cases_broken {
            self.screen.note = Some(
                "設定のファイルを読めていないので、変更できません。ファイルを直してから起動し直してください"
                    .into(),
            );
            cx.notify();
        }
        self.cases_broken
    }

    /// 案件を変えて保存する
    pub fn edit_cases(&mut self, edit: impl FnOnce(&mut Cases), cx: &mut Context<Self>) {
        if self.refuse_when_broken(cx) {
            return;
        }
        edit(&mut self.cases);
        self.screen.note = cases::save(&self.cases).err();
        self.load_github(cx);
        cx.notify();
    }

    /// 選びかけ・入力しかけのものをやめる
    fn close_forms(&mut self) {
        self.screen.picking = None;
        self.screen.usage_form = None;
        self.screen.reporting = None;
        self.screen.renaming = false;
        self.screen.deleting = false;
        self.screen.note = None;
        self.screen.connecting = None;
        self.screen.selected_link = None;
    }

    fn select_case(&mut self, id: u64, cx: &mut Context<Self>) {
        self.close_forms();
        self.screen.selected = Some(id);
        self.load_github(cx);
        cx.notify();
    }

    fn add_case(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_forms();
        let mut added = None;
        self.edit_cases(|cases| added = Some(cases.add("新しい案件")), cx);
        if added.is_some() {
            self.screen.selected = added;
            self.start_rename(window, cx);
        }
    }

    fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.current_case().map(|c| c.name.clone()) else {
            return;
        };
        self.screen.picking = None;
        self.screen.usage_form = None;
        self.screen.reporting = None;
        self.screen.deleting = false;
        self.screen.renaming = true;
        self.name_input
            .update(cx, |input, cx| input.start(&name, window, cx));
        cx.notify();
    }

    fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).value().trim().to_string();
        let Some(id) = self.current_case().map(|c| c.id) else {
            return;
        };
        if name.is_empty() {
            self.screen.note = Some("案件の名前を入れてください".into());
            cx.notify();
            return;
        }
        self.screen.renaming = false;
        self.edit_cases(|cases| cases.rename(id, &name), cx);
    }

    /// 名前の入力欄で起きたことを受ける
    pub fn on_name_input(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {}
            InputEvent::Submitted => self.finish_rename(cx),
            InputEvent::Cancelled => {
                self.screen.renaming = false;
                cx.notify();
            }
        }
    }

    /// 絞り込みの入力欄で起きたことを受ける
    pub fn on_filter_input(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Cancelled) {
            self.screen.picking = None;
        }
        cx.notify();
    }

    fn start_usage(&mut self, project: &ProjectRef, window: &mut Window, cx: &mut Context<Self>) {
        self.close_forms();
        self.screen.usage_form = Some(UsageForm {
            project: project.clone(),
            usage: project.usage.clone(),
        });
        self.note_input
            .update(cx, |input, cx| input.start(&project.usage.note, window, cx));
        cx.notify();
    }

    fn change_usage(&mut self, change: impl FnOnce(&mut Usage), cx: &mut Context<Self>) {
        if let Some(form) = &mut self.screen.usage_form {
            change(&mut form.usage);
            cx.notify();
        }
    }

    fn finish_usage(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current_case().map(|c| c.id) else {
            return;
        };
        let Some(UsageForm { project, mut usage }) = self.screen.usage_form.take() else {
            return;
        };
        usage.note = self.note_input.read(cx).value().trim().to_string();
        self.edit_cases(|cases| cases.set_usage(id, &project, usage), cx);
    }

    /// 使い方のメモの入力欄で起きたことを受ける
    pub fn on_note_input(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {}
            InputEvent::Submitted => self.finish_usage(cx),
            InputEvent::Cancelled => {
                self.screen.usage_form = None;
                cx.notify();
            }
        }
    }

    fn choose_report(&mut self, repo_id: u64, basis: Option<ReportBasis>, cx: &mut Context<Self>) {
        if let Some(id) = self.current_case().map(|c| c.id) {
            self.screen.reporting = None;
            self.edit_cases(|cases| cases.set_report(id, repo_id, basis), cx);
        }
    }

    /// リポジトリの運用を変える（変わるのはこのアプリの設定だけ）
    fn change_workflow(
        &mut self,
        repo_id: u64,
        change: impl FnOnce(&mut Workflow),
        cx: &mut Context<Self>,
    ) {
        let Some(case) = self.current_case() else {
            return;
        };
        let (id, mut workflow) = (case.id, case.workflow(repo_id));
        change(&mut workflow);
        self.edit_cases(|cases| cases.set_workflow(id, repo_id, workflow), cx);
    }

    fn delete_case(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current_case().map(|c| c.id) else {
            return;
        };
        self.close_forms();
        self.screen.selected = None;
        self.edit_cases(|cases| cases.remove(id), cx);
    }

    fn start_picking(&mut self, picking: Picking, window: &mut Window, cx: &mut Context<Self>) {
        self.close_forms();
        self.screen.picking = Some(picking);
        self.filter_input
            .update(cx, |input, cx| input.start("", window, cx));
        if picking == Picking::Project && matches!(self.projects, ProjectList::NotLoaded) {
            self.load_projects(cx);
        }
        cx.notify();
    }

    /// 登録した Backlog のスペースごとに、プロジェクトの一覧を取る
    pub fn load_projects(&mut self, cx: &mut Context<Self>) {
        let spaces: Vec<String> = match &self.backlog {
            // スペースの一覧を読み終えたら、`load_backlog` がもう一度呼ぶ
            None => return,
            Some(Ok(spaces)) => spaces.iter().map(|s| s.space.clone()).collect(),
            Some(Err(e)) => {
                self.projects = ProjectList::Loaded(vec![("Backlog".into(), Err(e.clone()))]);
                cx.notify();
                return;
            }
        };
        self.projects = ProjectList::Loading;
        Self::run_in_background(
            cx,
            move || {
                spaces
                    .into_iter()
                    .map(|space| {
                        let result = backlog::list_projects(&space);
                        (space, result)
                    })
                    .collect()
            },
            |view, result, _| view.projects = ProjectList::Loaded(result),
        );
        cx.notify();
    }

    fn choose_project(&mut self, project: ProjectRef, cx: &mut Context<Self>) {
        if let Some(id) = self.current_case().map(|c| c.id) {
            self.screen.picking = None;
            self.edit_cases(|cases| cases.add_project(id, project), cx);
        }
    }

    fn choose_issues(&mut self, repo_id: u64, cx: &mut Context<Self>) {
        if let Some(id) = self.current_case().map(|c| c.id) {
            self.screen.picking = None;
            self.edit_cases(|cases| cases.add_issues(id, repo_id), cx);
        }
    }

    fn choose_repo(&mut self, repo: RepoRef, cx: &mut Context<Self>) {
        if let Some(id) = self.current_case().map(|c| c.id) {
            self.screen.picking = None;
            self.edit_cases(|cases| cases.add_repo(id, repo), cx);
        }
    }

    /// 共有フォルダを選んでもらい、案件に入れる（中は読まない）
    fn add_share(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current_case().map(|c| c.id) else {
            return;
        };
        self.close_forms();
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("追加する".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = selected.await;
            this.update(cx, |view, cx| match result {
                Ok(Ok(Some(paths))) => {
                    for path in paths {
                        let path = path.to_string_lossy().into_owned();
                        view.put_share(id, &path, None, cx);
                    }
                    view.check_shares(cx);
                }
                Ok(Err(e)) => {
                    view.screen.note = Some(format!("フォルダを選べません（{e}）"));
                    cx.notify();
                }
                // やめた
                _ => {}
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// 共有フォルダがあるかを確かめる（あるかどうかだけを見る）
    pub fn check_shares(&mut self, cx: &mut Context<Self>) {
        let shares: Vec<String> = self.cases.iter().flat_map(|c| c.shares.clone()).collect();
        self.share_check += 1;
        let check = self.share_check;
        Self::run_in_background(
            cx,
            move || {
                shares
                    .into_iter()
                    .map(|path| {
                        let found = Path::new(&path).is_dir();
                        (path, found)
                    })
                    .collect()
            },
            move |view, found, _| {
                // 遅れて届いた古い結果で、あとから入れたフォルダの結果を消さない
                if view.share_check == check {
                    view.share_found = found;
                }
            },
        );
    }

    fn recheck_case(&mut self, cx: &mut Context<Self>) {
        let Some(case) = self.current_case() else {
            return;
        };
        let locations: Vec<Location> = case
            .repos
            .iter()
            .flat_map(|r| self.locals.locations_of(r.id).cloned())
            .collect();
        let repos: Vec<u64> = case.repos.iter().map(|r| r.id).collect();
        if self.github_ready() {
            // 読んでいる途中のものは、そのまま待つ
            self.rules
                .retain(|id, rules| rules.is_none() || !repos.contains(id));
            self.issues
                .retain(|id, facts| facts.is_none() || !repos.contains(id));
            self.load_github(cx);
        }
        let mut places: Vec<Place> = Vec::new();
        for location in locations {
            let place = Place::of(&location);
            if !places.contains(&place) {
                places.push(place);
            }
            self.check_local(location, true, cx);
        }
        for place in places {
            self.recheck_client(place, cx);
        }
        self.check_shares(cx);
    }

    /// 作業場所の箱に出す、その場所の Claude Code から project-bridge を使えるか
    fn client_badge(&self, place: &Place) -> (SharedString, u32) {
        let status = self.clients.iter().find(|(p, _)| p == place);
        let (text, color) = match status.and_then(|(_, status)| status.as_ref()) {
            Some(status) => (status.short(), client_color(status)),
            None => ("確認中", COLOR_MUTED),
        };
        let label = format!("project-bridge: {text}（{}）", place.name());
        (label.into(), color)
    }

    /// 案件の画面
    pub fn case_screen(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut screen = div().flex().flex_col().gap_4().child(self.case_tabs(cx));
        let note = self.screen.note.as_ref().map(|note| {
            div()
                .text_color(rgb(COLOR_LINK))
                .child(SharedString::from(note.clone()))
        });
        let Some(case) = self.current_case() else {
            return screen.children(note).child(
                div().text_color(rgb(COLOR_MUTED)).child(
                    "案件がありません。「案件を追加」で作り、Backlog のプロジェクトとリポジトリを入れてください",
                ),
            );
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_lg()
            .bg(rgb(COLOR_PANEL))
            .child(self.case_header(case, cx))
            .children(note);
        if let Some(picking) = self.screen.picking {
            panel = panel.child(self.picker(picking, case, cx));
        }
        // 開いている間に案件から外したものは出さない
        if let Some(form) = &self.screen.usage_form
            && case.projects.iter().any(|p| p.same(&form.project))
        {
            panel = panel.child(self.usage_form(form, cx));
        }
        if let Some(id) = self.screen.reporting
            && let Some(repo) = case.repos.iter().find(|r| r.id == id)
        {
            panel = panel.child(report_form(case, repo, cx));
        }
        panel = panel
            .child(self.case_map(case, window, cx))
            .children(self.rules_list(case, cx));
        screen = screen.child(panel);
        screen
    }

    /// 案件を選ぶところ
    fn case_tabs(&self, cx: &mut Context<Self>) -> Div {
        let current = self.current_case().map(|c| c.id);
        let mut tabs = div().flex().flex_wrap().items_center().gap_2();
        for case in self.cases.iter() {
            let id = case.id;
            let selected = current == Some(id);
            tabs = tabs.child(
                div()
                    .id(("case-tab", id))
                    .max_w(px(260.))
                    .truncate()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if selected { COLOR_BUTTON } else { COLOR_PANEL }))
                    .bg(rgb(if selected { COLOR_PANEL } else { COLOR_INPUT }))
                    .text_color(rgb(if selected { COLOR_TEXT } else { COLOR_MUTED }))
                    .cursor_pointer()
                    .child(SharedString::from(case.name.clone()))
                    .drag_over::<Dragged>(move |style, dragged, _, _| {
                        if !selected && matches!(dragged.item, Item::Repo(_)) {
                            style.bg(rgb(COLOR_OVER))
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |view, dragged: &Dragged, _, cx| {
                        view.dropped_on_case(dragged, id, cx)
                    }))
                    .on_click(
                        cx.listener(move |view, _: &ClickEvent, _, cx| view.select_case(id, cx)),
                    ),
            );
        }
        tabs.child(button_with_window(
            "case-add",
            "案件を追加",
            cx,
            |v, window, cx| v.add_case(window, cx),
        ))
    }

    fn case_header(&self, case: &Case, cx: &mut Context<Self>) -> Div {
        let header = div().flex().items_center().gap_2();
        if self.screen.renaming {
            return header
                .child(div().flex_1().min_w_0().child(self.name_input.clone()))
                .child(button("case-rename-ok", "決定", cx, |v, cx| {
                    v.finish_rename(cx)
                }))
                .child(button("case-rename-cancel", "やめる", cx, |v, cx| {
                    v.screen.renaming = false;
                    cx.notify();
                }));
        }
        if self.screen.deleting {
            return header
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(SharedString::from(format!(
                            "「{}」をこのアプリから消しますか？（リポジトリ・フォルダ・Backlog には触れません）",
                            case.name
                        ))),
                )
                .child(button("case-delete-ok", "消す", cx, |v, cx| v.delete_case(cx)))
                .child(button("case-delete-cancel", "やめる", cx, |v, cx| {
                    v.screen.deleting = false;
                    cx.notify();
                }));
        }
        header
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .child(SharedString::from(case.name.clone())),
            )
            .child(link("case-recheck", "再確認", cx, |v, _, cx| {
                v.recheck_case(cx)
            }))
            .child(link(
                "case-rename",
                "名前を変える",
                cx,
                |v, window, cx| v.start_rename(window, cx),
            ))
            .child(link("case-delete", "案件を消す", cx, |v, _, cx| {
                v.close_forms();
                v.screen.deleting = true;
                cx.notify();
            }))
    }

    /// つながりの図
    fn case_map(&self, case: &Case, window: &Window, cx: &mut Context<Self>) -> Div {
        let repos: Vec<RepoView> = case.repos.iter().map(|r| self.repo_view(r)).collect();
        // ナレッジのあるリポジトリがすべて切り離し済みなら、共有フォルダは要らない
        let known: Vec<Sources> = repos.iter().filter_map(|r| r.sources).collect();
        let detached = !known.is_empty() && known.iter().all(|s| *s == Sources::Detached);
        let shares: &[String] = if detached { &[] } else { &case.shares };
        let repo_index = |id: u64| case.repos.iter().position(|r| r.id == id);
        let issue_repos = case.issue_repos();
        let project_links: Vec<(usize, usize)> =
            case.project_links
                .iter()
                .filter_map(|link| {
                    let project = case.projects.iter().position(|p| link.is_of(p))?;
                    Some((project, repo_index(link.repo_id)?))
                })
                // Issue の箱は、プロジェクトの箱の後ろに並べ、そのリポジトリにつなぐ
                .chain(
                    issue_repos.iter().enumerate().filter_map(|(i, repo)| {
                        Some((case.projects.len() + i, repo_index(repo.id)?))
                    }),
                )
                .collect();
        let share_links: Vec<(usize, usize)> = case
            .share_links
            .iter()
            .filter_map(|link| {
                let share = shares.iter().position(|s| *s == link.share)?;
                Some((share, repo_index(link.repo_id)?))
            })
            .collect();
        let width = (f32::from(window.viewport_size().width) - MAP_MARGIN).max(MIN_MAP_WIDTH);
        let column_width = case_map::column_width(width);
        let task_heights: Vec<f32> = case
            .projects
            .iter()
            .map(|p| usage_badges(&p.usage))
            .chain(
                issue_repos
                    .iter()
                    .map(|r| issue_badges(self.issue_facts(r))),
            )
            .map(|badges| box_height(&badges, column_width))
            .collect();
        let repo_sizes: Vec<(usize, f32)> = repos
            .iter()
            .map(|r| {
                let badges = report_badges(case, r.repo.id);
                (r.locations.len(), box_height(&badges, column_width))
            })
            .collect();
        let mut map = case_map::layout(&case_map::Input {
            width,
            projects: &task_heights,
            repos: &repo_sizes,
            // どの作業場所にも、使えるかのバッジが 1 つ付く
            folder_height: BOX_HEIGHT + BADGE_ROW,
            shares: shares.len(),
            project_links: &project_links,
            share_links: &share_links,
        });
        self.move_boxes(&mut map, case, &repos, shares, width, window);
        let lines = map_lines(case, &repos, shares, &map);

        let column = |title: &'static str, note: &'static str, add: Stateful<Div>| {
            div()
                .w(px(map.column_width))
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().flex_1().child(title))
                        .child(add),
                )
                .child(div().text_xs().text_color(rgb(COLOR_MUTED)).child(note))
        };
        let headers = div()
            .flex()
            .gap(px(COLUMN_GAP))
            .child(column(
                "タスク管理",
                "Backlog か GitHub の Issue",
                link("map-add-project", "＋ 追加", cx, |v, window, cx| {
                    v.start_picking(Picking::Project, window, cx)
                }),
            ))
            .child(column(
                "GitHub",
                "コードとナレッジ",
                link("map-add-repo", "＋ 追加", cx, |v, window, cx| {
                    v.start_picking(Picking::Repo, window, cx)
                }),
            ))
            .child(column(
                "この PC",
                "人によって場所が違うもの",
                link("map-add-share", "＋ 共有フォルダ", cx, |v, _, cx| {
                    v.add_share(cx)
                }),
            ));

        // 線の上に出す「外す」は、箱より手前に描く
        let unlink = self.unlink_button(case.id, &lines, cx);
        let mut canvas = self
            .map_surface(lines, map.column_width, cx)
            .w(px(width))
            .h(px(map.height));
        let place = |position: &Position, card: Card| map_box(position, map.column_width, card);

        if task_heights.is_empty() {
            canvas = canvas.child(place(
                &map.projects[0],
                Card::missing(
                    "タスク管理が未設定",
                    "Backlog か GitHub の Issue を選んでください",
                    link("map-first-project", "選ぶ", cx, |v, window, cx| {
                        v.start_picking(Picking::Project, window, cx)
                    }),
                ),
            ));
        }
        for (i, (project, position)) in case.projects.iter().zip(&map.projects).enumerate() {
            let item = Item::Project(project.clone());
            let card =
                place(position, project_card(i, case.id, project, cx)).h(px(task_heights[i]));
            canvas = canvas.child(self.item_box(("map-project", i), card, item, cx));
        }

        let issue_boxes = map.projects.iter().skip(case.projects.len());
        for (i, (repo, position)) in issue_repos.iter().zip(issue_boxes).enumerate() {
            let card = issue_card(i, case.id, repo, self.issues.get(&repo.id), cx);
            let height = task_heights[case.projects.len() + i];
            canvas = canvas.child(place(position, card).h(px(height)));
        }

        if repos.is_empty() {
            canvas = canvas.child(place(
                &map.repos[0],
                Card::missing(
                    "リポジトリが未設定",
                    "GitHub のリポジトリを選んでください",
                    link("map-first-repo", "選ぶ", cx, |v, window, cx| {
                        v.start_picking(Picking::Repo, window, cx)
                    }),
                ),
            ));
        }
        for (i, (repo, position)) in repos.iter().zip(&map.repos).enumerate() {
            let item = Item::Repo(repo.repo.clone());
            let card = place(position, repo_card(i, case, repo, cx)).h(px(repo_sizes[i].1));
            canvas = canvas.child(self.item_box(("map-repo", i), card, item, cx));
            let folders = &map.folders[i];
            if repo.locations.is_empty() {
                let target = repo.repo.clone();
                let missing = place(
                    &folders[0],
                    Card::missing(
                        "作業場所が未設定",
                        "この PC のクローンを選ぶか、落としてください",
                        link(("map-first-folder", i), "選ぶ", cx, move |v, _, cx| {
                            v.add_local(target.clone(), cx)
                        }),
                    ),
                );
                canvas = canvas.child(takes_folders(missing, repo.repo.clone(), cx));
            }
            for (k, (location, position)) in repo.locations.iter().zip(folders).enumerate() {
                let info = self.local_info.get(location);
                let client = self.client_badge(&Place::of(location));
                canvas = canvas.child(
                    place(
                        position,
                        folder_card(&format!("{i}-{k}"), location, info, client, cx),
                    )
                    .h(px(BOX_HEIGHT + BADGE_ROW)),
                );
            }
        }

        if detached {
            canvas = canvas.child(place(
                &map.shares[0],
                Card {
                    title: "原本とは切り離し済み".into(),
                    is_path: false,
                    detail: "ナレッジを正とするので、共有フォルダは不要".into(),
                    detail_color: COLOR_MUTED,
                    border: COLOR_PANEL,
                    badges: Vec::new(),
                    links: Vec::new(),
                },
            ));
        } else if shares.is_empty() {
            canvas = canvas.child(place(
                &map.shares[0],
                Card {
                    title: "共有フォルダは未設定".into(),
                    is_path: false,
                    detail: "原本を取り込む人だけ設定すればよい".into(),
                    detail_color: COLOR_MUTED,
                    border: COLOR_PANEL,
                    badges: Vec::new(),
                    links: Vec::new(),
                },
            ));
        }
        for (i, (share, position)) in shares.iter().zip(&map.shares).enumerate() {
            let found = self.share_found.get(share).copied();
            let item = Item::Share(share.clone());
            let card = place(position, share_card(i, case.id, share, found, cx));
            canvas = canvas.child(self.item_box(("map-share", i), card, item, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(COLOR_MUTED))
                    .child(SharedString::from(self.map_hint(cx))),
            )
            .child(headers)
            .child(canvas.children(unlink))
    }

    /// 図の使い方。操作の途中なら、次にすること
    fn map_hint(&self, cx: &App) -> String {
        if let Some(item) = &self.screen.connecting {
            return format!("「{}」をつなぐ箱を押してください", item.label());
        }
        if self.screen.selected_link.is_some() {
            return "「外す」を押すと線だけが消えます。箱は残ります".into();
        }
        if self.screen.dragging.is_some() {
            return "色の付いた箱の上で放すとつながります".into();
        }
        if cx.has_active_drag() {
            return "リポジトリのクローンは作業場所に、それ以外は共有フォルダに入れます".into();
        }
        "箱から箱へドラッグするか、続けて押すとつながります。線を押すと外せます".into()
    }

    /// 並べ直したときに箱が動いて見えるよう、いま描く位置に置き換える
    fn move_boxes(
        &self,
        map: &mut case_map::Map,
        case: &Case,
        repos: &[RepoView],
        shares: &[String],
        width: f32,
        window: &Window,
    ) {
        let mut boxes: Vec<(String, &mut Position)> = Vec::new();
        // 何も入っていない列にも、「未設定」の箱が 1 つある
        let count = case.projects.len().min(map.projects.len());
        let (project_boxes, issue_boxes) = map.projects.split_at_mut(count);
        for (project, position) in case.projects.iter().zip(project_boxes) {
            boxes.push((
                format!("project {} {}", project.space, project.id),
                position,
            ));
        }
        for (repo, position) in case.issue_repos().into_iter().zip(issue_boxes) {
            boxes.push((format!("issues {}", repo.id), position));
        }
        for ((repo, position), folders) in repos.iter().zip(&mut map.repos).zip(&mut map.folders) {
            boxes.push((format!("repo {}", repo.repo.id), position));
            for (i, position) in folders.iter_mut().enumerate() {
                let place = repo.locations.get(i).map(Location::label);
                let id = format!("folder {} {}", repo.repo.id, place.unwrap_or_default());
                boxes.push((id, position));
            }
        }
        for (share, position) in shares.iter().zip(&mut map.shares) {
            boxes.push((format!("share {share}"), position));
        }
        let targets: HashMap<String, Position> =
            boxes.iter().map(|(id, p)| (id.clone(), **p)).collect();
        let scene = format!("{} {width}", case.id);
        let (now, moving) = self
            .screen
            .motion
            .borrow_mut()
            .update(scene, targets, Instant::now());
        for (id, position) in boxes {
            if let Some(shown) = now.get(&id) {
                *position = *shown;
            }
        }
        if moving {
            window.request_animation_frame();
        }
    }

    /// 図の地。線を描き、線を選ぶ操作と、箱のないところに落とす操作を受ける
    fn map_surface(
        &self,
        lines: Vec<MapLine>,
        column_width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let find = {
            let origin = self.screen.map_origin.clone();
            let lines: Vec<(Curve, Link)> = lines
                .iter()
                .filter_map(|line| Some((line.curve, line.link.clone()?)))
                .collect();
            Rc::new(move |mouse: Point<Pixels>| {
                let at = mouse - origin.get();
                let at = Position {
                    x: f32::from(at.x),
                    y: f32::from(at.y),
                };
                // 線があるのは列の間だけ
                if at.x.rem_euclid(column_width + COLUMN_GAP) <= column_width {
                    return None;
                }
                lines
                    .iter()
                    .map(|(curve, link)| (curve.distance(at), link))
                    .filter(|(distance, _)| *distance <= LINE_REACH)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, link)| link.clone())
            })
        };
        let find_hovered = find.clone();
        div()
            .id("map")
            .relative()
            .flex_shrink_0()
            .when(self.screen.hovered_link.is_some(), |map| {
                map.cursor(CursorStyle::PointingHand)
            })
            .child(self.line_canvas(lines, column_width))
            .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, _, cx| {
                let hovered = if cx.has_active_drag() {
                    None
                } else {
                    find_hovered(event.position)
                };
                if view.screen.hovered_link != hovered {
                    view.screen.hovered_link = hovered;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
                // ドラッグを終えたときにも呼ばれる
                if !cx.has_active_drag() {
                    view.screen.connecting = None;
                    view.screen.selected_link = find(event.position());
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|view, dragged: &Dragged, _, cx| view.dropped_on_map(dragged, cx)))
            .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                view.dropped_folders(paths, None, cx)
            }))
    }

    /// 線と、ドラッグしている間の、箱からマウスまでの線を描く
    fn line_canvas(&self, lines: Vec<MapLine>, column_width: f32) -> Canvas<()> {
        let origin = self.screen.map_origin.clone();
        let (hovered, selected) = (
            self.screen.hovered_link.clone(),
            self.screen.selected_link.clone(),
        );
        // フォルダを外から落とすときは、箱からの線を描かない
        let drag_start = self
            .screen
            .dragging
            .as_ref()
            .and_then(|_| self.screen.drag_start.get());
        canvas(
            move |bounds: Bounds<Pixels>, _, _| origin.set(bounds.origin),
            move |bounds, _, window, cx| {
                for line in &lines {
                    let active =
                        line.link.is_some() && (line.link == hovered || line.link == selected);
                    let color = if active { COLOR_FOCUS } else { COLOR_LINE };
                    let width = if active { 2.5 } else { 1.5 };
                    paint_curve(
                        &line.curve,
                        line.dashed,
                        width,
                        color,
                        bounds.origin,
                        window,
                    );
                }
                if let Some(start) = drag_start
                    && cx.has_active_drag()
                {
                    let mouse = window.mouse_position() - bounds.origin;
                    let end = Position {
                        x: f32::from(mouse.x),
                        y: f32::from(mouse.y),
                    };
                    // マウスのある側の端から出す
                    let x = if end.x > start.x + column_width / 2. {
                        start.x + column_width
                    } else {
                        start.x
                    };
                    let start = Position {
                        x,
                        y: start.y + BOX_HEIGHT / 2.,
                    };
                    let curve = Curve { start, end };
                    paint_curve(&curve, false, 2., COLOR_FOCUS, bounds.origin, window);
                }
            },
        )
        .absolute()
        .size_full()
    }

    /// 選んだ線の真ん中に出す「外す」
    fn unlink_button(&self, id: u64, lines: &[MapLine], cx: &mut Context<Self>) -> Option<Div> {
        const WIDTH: f32 = 44.;
        const HEIGHT: f32 = 24.;
        let selected = self.screen.selected_link.clone()?;
        let line = lines
            .iter()
            .find(|line| line.link.as_ref() == Some(&selected))?;
        let middle = line.curve.middle();
        Some(
            div()
                .absolute()
                .left(px(middle.x - WIDTH / 2.))
                .top(px(middle.y - HEIGHT / 2.))
                .child(
                    link("map-unlink", "外す", cx, move |view, _, cx| {
                        view.screen.selected_link = None;
                        view.screen.hovered_link = None;
                        view.edit_cases(|cases| cases.unlink(id, &selected), cx);
                    })
                    .w(px(WIDTH))
                    .h(px(HEIGHT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(COLOR_FOCUS))
                    .bg(rgb(COLOR_INPUT))
                    .occlude(),
                ),
        )
    }

    /// つなげられる箱にする（つかむ・受ける・押す）
    fn item_box(
        &self,
        id: impl Into<ElementId>,
        card: Div,
        item: Item,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let source = self
            .screen
            .dragging
            .as_ref()
            .or(self.screen.connecting.as_ref());
        let connectable = source.is_some_and(|source| source.link_to(&item).is_some());
        let card = match &item {
            Item::Repo(repo) => takes_folders(card, repo.clone(), cx),
            _ => card,
        };
        let (over, target, clicked) = (item.clone(), item.clone(), item.clone());
        let drag_start = self.screen.drag_start.clone();
        let origin = self.screen.map_origin.clone();
        let card = card
            .id(id)
            .cursor_grab()
            .when(connectable, |card| {
                card.border_color(rgb(COLOR_FOCUS)).bg(rgb(COLOR_TARGET))
            })
            .when(source == Some(&item), |card| {
                card.border_color(rgb(COLOR_FOCUS))
            })
            .drag_over::<Dragged>(move |style, dragged, _, _| {
                if dragged.item.link_to(&over).is_some() {
                    style.bg(rgb(COLOR_OVER))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |view, dragged: &Dragged, _, cx| {
                view.dropped_on_item(dragged, &target, cx)
            }))
            .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                // 図の地まで届くと、選んだものが取り消される
                cx.stop_propagation();
                view.item_clicked(&clicked, cx)
            }));
        draggable(card, item, true, cx, move |offset, window| {
            let corner = window.mouse_position() - offset - origin.get();
            drag_start.set(Some(Position {
                x: f32::from(corner.x),
                y: f32::from(corner.y),
            }));
        })
    }

    fn repo_view(&self, repo: &RepoRef) -> RepoView {
        let locations: Vec<Location> = self.locals.locations_of(repo.id).cloned().collect();
        let infos: Vec<Option<&LocalInfo>> =
            locations.iter().map(|l| self.local_info.get(l)).collect();
        // 作業場所のうち、最初にナレッジを確かめられたものを使う
        let known = infos
            .iter()
            .flatten()
            .find_map(|info| info.knowledge.as_ref());
        let (detail, sources) = match known {
            Some(Ok(Some(summary))) => {
                let sources = match summary.sources {
                    Sources::Connected => "原本と接続中",
                    Sources::Detached => "原本と切り離し済み",
                    Sources::Unknown => "原本との接続は宣言なし",
                };
                (
                    format!("ナレッジ {} ページ ・ {sources}", summary.pages),
                    Some(summary.sources),
                )
            }
            Some(Ok(None)) => ("ナレッジなし".to_string(), None),
            Some(Err(e)) => (format!("ナレッジを確かめられません: {e}"), None),
            None if infos.iter().any(Option::is_none) => ("確認しています…".to_string(), None),
            None => ("ナレッジは未確認".to_string(), None),
        };
        RepoView {
            repo: repo.clone(),
            locations,
            detail,
            sources,
        }
    }

    /// リポジトリごとの、ブランチと PR のルール。ふだんは 1 行にたたみ、押すと詳細を出す
    fn rules_list(&self, case: &Case, cx: &mut Context<Self>) -> Option<Div> {
        if case.repos.is_empty() {
            return None;
        }
        let mut list = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child("ブランチと PR の運用")
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(COLOR_MUTED))
                        .child("GitHub のルールが許す範囲で選べます。GitHub の設定は変えません"),
                ),
        );
        for repo in &case.repos {
            let id = repo.id;
            let open = self.screen.open_rules.contains(&id);
            let rules = self.rules.get(&id);
            let plan = match rules {
                Some(Some(Ok(rules))) => case.workflow(id).plan(rules),
                _ => None,
            };
            let (summary, color) = match rules {
                Some(Some(Ok(rules))) => match &plan {
                    Some(plan) if plan.problems.is_empty() => (
                        format!("運用: {} ・ {}", plan.summary(), rules.summary()),
                        COLOR_TEXT,
                    ),
                    Some(plan) => (
                        format!(
                            "運用がルールに合いません: {} ・ {}",
                            plan.summary(),
                            rules.summary()
                        ),
                        COLOR_LINK,
                    ),
                    None => (rules.summary(), COLOR_TEXT),
                },
                Some(Some(Err(e))) => (format!("取れませんでした: {e}"), COLOR_NG),
                Some(None) => ("確認しています…".into(), COLOR_MUTED),
                None if matches!(self.github, GithubState::Checking) => {
                    ("確認しています…".into(), COLOR_MUTED)
                }
                None => ("GitHub にログインすると読めます".into(), COLOR_MUTED),
            };
            let header = div()
                .id(("rules", id))
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .text_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(COLOR_OVER)))
                .child(
                    div()
                        .w(px(14.))
                        .flex_shrink_0()
                        .text_color(rgb(COLOR_FOCUS))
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
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    let open = &mut view.screen.open_rules;
                    if !open.remove(&id) {
                        open.insert(id);
                    }
                    cx.notify();
                }));
            let form = plan
                .filter(|_| open)
                .map(|plan| workflow_form(id, &plan, cx));
            let details = open.then(|| rules_details(rules.and_then(Option::as_ref)));
            list = list.child(
                div()
                    .rounded_md()
                    .overflow_hidden()
                    .bg(rgb(COLOR_INPUT))
                    .child(header)
                    .children(form)
                    .children(details),
            );
        }
        Some(list)
    }

    /// Backlog のプロジェクトの使い方を変える欄
    fn usage_form(&self, form: &UsageForm, cx: &mut Context<Self>) -> Div {
        let row = |label: &'static str| {
            div().flex().flex_wrap().items_center().gap_2().child(
                div()
                    .w(px(130.))
                    .flex_shrink_0()
                    .text_sm()
                    .text_color(rgb(COLOR_MUTED))
                    .child(label),
            )
        };
        let mut purposes = row("用途（複数可）");
        for (i, purpose) in Purpose::ALL.into_iter().enumerate() {
            let on = form.usage.purposes.contains(&purpose);
            purposes = purposes.child(chip(("usage-purpose", i), purpose.label(), on).on_click(
                cx.listener(move |view, _: &ClickEvent, _, cx| {
                    view.change_usage(|usage| usage.toggle(purpose), cx)
                }),
            ));
        }
        let mut audience = row("閲覧範囲");
        let choices = Audience::ALL.map(Some).into_iter().chain([None]);
        for (i, value) in choices.enumerate() {
            let label = value.map_or("未設定", Audience::label);
            audience = audience.child(
                chip(("usage-audience", i), label, form.usage.audience == value).on_click(
                    cx.listener(move |view, _: &ClickEvent, _, cx| {
                        view.change_usage(|usage| usage.audience = value, cx)
                    }),
                ),
            );
        }
        let mut ai_write = row("AI の書き込み");
        let choices = [(Some(true), "可"), (Some(false), "不可"), (None, "未設定")];
        for (i, (value, label)) in choices.into_iter().enumerate() {
            ai_write = ai_write.child(
                chip(("usage-ai-write", i), label, form.usage.ai_write == value).on_click(
                    cx.listener(move |view, _: &ClickEvent, _, cx| {
                        view.change_usage(|usage| usage.ai_write = value, cx)
                    }),
                ),
            );
        }
        let project = &form.project;
        form_box()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(format!(
                                "{} {}（{}）の使い方",
                                project.key, project.name, project.space
                            ))),
                    )
                    .child(button("usage-ok", "決定", cx, |v, cx| v.finish_usage(cx)))
                    .child(button("usage-cancel", "やめる", cx, |v, cx| {
                        v.screen.usage_form = None;
                        cx.notify();
                    })),
            )
            .child(purposes)
            .child(audience)
            .child(ai_write)
            .child(self.note_input.clone())
    }

    /// 案件に足すものを選ぶ欄
    /// 読めた Issue の事実（確認中か、読めなければ None）
    fn issue_facts(&self, repo: &RepoRef) -> Option<&IssueFacts> {
        self.issues.get(&repo.id)?.as_ref()?.as_ref().ok()
    }

    fn picker(&self, picking: Picking, case: &Case, cx: &mut Context<Self>) -> Div {
        let title = match picking {
            Picking::Project => {
                "追加する Backlog のプロジェクトを、押すか、下の図へドラッグしてください"
            }
            Picking::Issues => "Issue でタスクを管理する、案件のリポジトリを押してください",
            Picking::Repo => "追加する GitHub のリポジトリを、押すか、下の図へドラッグしてください",
        };
        // タスク管理に入れるものの種類
        let kinds = (picking != Picking::Repo).then(|| {
            let kinds = [
                ("Backlog のプロジェクト", Picking::Project),
                ("GitHub の Issue", Picking::Issues),
            ];
            let mut chips = div().flex().gap_2();
            for (i, (label, kind)) in kinds.into_iter().enumerate() {
                chips = chips.child(chip(("picker-kind", i), label, picking == kind).on_click(
                    cx.listener(move |view, _: &ClickEvent, window, cx| {
                        view.start_picking(kind, window, cx)
                    }),
                ));
            }
            chips
        });
        let picker = form_box()
            .children(kinds)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(title))
                    .children((picking != Picking::Issues).then(|| {
                        button("picker-reload", "一覧を更新", cx, move |v, cx| {
                            match picking {
                                Picking::Project => v.load_projects(cx),
                                // 案件のリポジトリを並べるだけなので、取り直すものはない
                                Picking::Issues => {}
                                Picking::Repo => v.load_repos(cx),
                            }
                        })
                    }))
                    .child(button("picker-cancel", "やめる", cx, |v, cx| {
                        v.screen.picking = None;
                        cx.notify();
                    })),
            )
            .child(self.filter_input.clone());
        let words: Vec<String> = self
            .filter_input
            .read(cx)
            .value()
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let rows = match picking {
            Picking::Project => self.project_rows(case, &words, cx),
            Picking::Issues => Self::issue_rows(case, &words, cx),
            Picking::Repo => self.repo_rows(case, &words, cx),
        };
        match rows {
            Err((text, color)) => {
                picker.child(div().text_color(rgb(color)).child(SharedString::from(text)))
            }
            Ok(rows) => {
                let mut list = div()
                    .id("picker")
                    .flex()
                    .flex_col()
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .track_scroll(&self.picker_scroll)
                    .on_scroll(Self::list_wheel("picker", &self.picker_scroll, cx))
                    .rounded_md()
                    .bg(rgb(COLOR_INPUT));
                for row in rows {
                    list = list.child(row);
                }
                picker.child(list)
            }
        }
    }

    /// Backlog のプロジェクトの行。出せるものがなければ、代わりに出す文と色を返す
    fn project_rows(
        &self,
        case: &Case,
        words: &[String],
        cx: &mut Context<Self>,
    ) -> Result<Vec<Stateful<Div>>, (String, u32)> {
        let spaces = match &self.projects {
            ProjectList::NotLoaded | ProjectList::Loading => {
                return Err(("プロジェクトの一覧を取っています…".into(), COLOR_MUTED));
            }
            ProjectList::Loaded(spaces) if spaces.is_empty() => {
                return Err((
                    "Backlog のスペースが登録されていません。「接続の設定」で登録し、「一覧を更新」を押してください"
                        .into(),
                    COLOR_NG,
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
                            .text_color(rgb(COLOR_NG))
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
                    .child(badge(project.key.clone(), COLOR_BACKLOG))
                    .child(row_text(project.name.clone(), Some(space.clone())))
                    .children(added.then(|| row_note("追加済み".into())));
                let row = self.picker_drag(row, Item::Project(project.clone()), cx);
                rows.push(
                    row.on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                        view.choose_project(project.clone(), cx)
                    })),
                );
            }
        }
        if rows.is_empty() {
            return Err(("合うプロジェクトがありません".into(), COLOR_MUTED));
        }
        Ok(rows)
    }

    /// Issue をタスク管理に使えるリポジトリ（案件に入っているもの）
    fn issue_rows(
        case: &Case,
        words: &[String],
        cx: &mut Context<Self>,
    ) -> Result<Vec<Stateful<Div>>, (String, u32)> {
        if case.repos.is_empty() {
            return Err((
                "先に、GitHub の列でリポジトリを追加してください".into(),
                COLOR_LINK,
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
                        cx.listener(move |view, _: &ClickEvent, _, cx| view.choose_issues(id, cx)),
                    ),
            );
        }
        if rows.is_empty() {
            return Err(("合うリポジトリがありません".into(), COLOR_MUTED));
        }
        Ok(rows)
    }

    fn repo_rows(
        &self,
        case: &Case,
        words: &[String],
        cx: &mut Context<Self>,
    ) -> Result<Vec<Stateful<Div>>, (String, u32)> {
        let repos: &[Repo] = match &self.repos {
            RepoList::NotLoaded => {
                return Err((
                    "GitHub にログインしていません。「接続の設定」でログインしてください".into(),
                    COLOR_NG,
                ));
            }
            RepoList::Loading => {
                return Err(("リポジトリの一覧を取っています…".into(), COLOR_MUTED));
            }
            RepoList::Failed(e) => return Err((e.clone(), COLOR_NG)),
            RepoList::Loaded(repos) => repos,
        };
        let mut rows = Vec::new();
        for repo in repos {
            let description = repo.description.clone().unwrap_or_default();
            if !matches(words, &[&repo.full_name, &description]) {
                continue;
            }
            let note = self.cases.case_of(repo.id).map(|owner| {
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
                    COLOR_MUTED,
                ))
                .child(badge(repo.permission.label(), COLOR_MUTED))
                .child(if repo.private {
                    badge("非公開", COLOR_FOCUS)
                } else {
                    badge("公開", COLOR_OK)
                });
            let target = RepoRef {
                id: repo.id,
                full_name: repo.full_name.clone(),
            };
            let row = self.picker_drag(row, Item::Repo(target.clone()), cx);
            rows.push(
                row.on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    view.choose_repo(target.clone(), cx)
                })),
            );
        }
        if rows.is_empty() {
            return Err(("合うリポジトリがありません".into(), COLOR_MUTED));
        }
        Ok(rows)
    }

    /// 選ぶ欄の行を、図へドラッグできるようにする
    fn picker_drag(&self, row: Stateful<Div>, item: Item, cx: &mut Context<Self>) -> Stateful<Div> {
        let drag_start = self.screen.drag_start.clone();
        draggable(row, item, false, cx, move |_, _| drag_start.set(None))
    }

    /// 画面全体でホイールが回された
    pub fn page_scrolled(&mut self) {
        self.wheel.page_scrolled(Instant::now());
    }
}

/// 図に出すリポジトリ
struct RepoView {
    repo: RepoRef,
    locations: Vec<Location>,
    detail: String,
    /// ナレッジがあるときの、原本との接続
    sources: Option<Sources>,
}

impl Card {
    /// 足りないものを知らせる箱
    fn missing(title: &str, detail: &str, action: Stateful<Div>) -> Self {
        Self {
            title: title.into(),
            is_path: false,
            detail: detail.into(),
            detail_color: COLOR_LINK,
            border: COLOR_LINK,
            badges: Vec::new(),
            links: vec![action],
        }
    }
}

/// 付けた使い方のバッジ。未設定のものは出さない
fn usage_badges(usage: &Usage) -> Vec<(SharedString, u32)> {
    let audience = usage.audience.map(|audience| match audience {
        Audience::Own => ("閲覧: 自社", COLOR_MUTED),
        Audience::Partner => ("閲覧: 協力会社", COLOR_LINK),
        Audience::Customer => ("閲覧: 顧客", COLOR_LINK),
    });
    let ai_write = usage.ai_write.map(|allowed| {
        if allowed {
            ("AI 書き込み可", COLOR_OK)
        } else {
            ("AI 書き込み不可", COLOR_MUTED)
        }
    });
    let purposes = usage.purpose_labels().into_iter();
    audience
        .into_iter()
        .chain(ai_write)
        .chain(purposes.map(|label| (label, COLOR_BACKLOG)))
        .map(|(label, color)| (label.into(), color))
        .collect()
}

/// リポジトリの箱に出す、作業報告のもとにするもの（未設定なら出さない）
fn report_badges(case: &Case, repo_id: u64) -> Vec<(SharedString, u32)> {
    if case.report_basis(repo_id) == Some(&ReportBasis::GithubIssues) {
        return vec![("作業報告: Issue".into(), COLOR_GITHUB)];
    }
    case.report_project(repo_id)
        .map(|p| (format!("作業報告: {}", p.key).into(), COLOR_BACKLOG))
        .into_iter()
        .collect()
}

/// バッジのおおよその幅（実際より狭く見積もると箱からはみ出すので、広めにする）
fn badge_width(label: &str) -> f32 {
    let chars = label.chars();
    let text: f32 = chars
        .map(|c| {
            if c.is_ascii() {
                BADGE_ASCII
            } else {
                BADGE_CHAR
            }
        })
        .sum();
    text + BADGE_PADDING
}

/// バッジがすべて収まる箱の高さ
fn box_height(badges: &[(SharedString, u32)], width: f32) -> f32 {
    let widths: Vec<f32> = badges.iter().map(|(label, _)| badge_width(label)).collect();
    let rows = case_map::wrapped_rows(&widths, BADGE_GAP, width - BOX_PADDING);
    BOX_HEIGHT + rows as f32 * BADGE_ROW
}

/// Issue の箱のバッジ。誰でも読めることは、書く前に気づけるように出す
fn issue_badges(facts: Option<&IssueFacts>) -> Vec<(SharedString, u32)> {
    let public = facts.is_some_and(|facts| facts.public);
    public
        .then(|| ("公開: 誰でも読める".into(), COLOR_LINK))
        .into_iter()
        .collect()
}

fn issue_card(
    index: usize,
    case_id: u64,
    repo: &RepoRef,
    facts: Option<&Option<Result<IssueFacts, String>>>,
    cx: &mut Context<MainView>,
) -> Card {
    let (text, detail_color) = match facts {
        Some(Some(Ok(IssueFacts { open: Some(n), .. }))) => (format!("未完了 {n} 件"), COLOR_MUTED),
        Some(Some(Ok(_))) => ("無効になっています".into(), COLOR_LINK),
        Some(Some(Err(e))) => (format!("取れませんでした: {e}"), COLOR_NG),
        Some(None) => ("確認しています…".into(), COLOR_MUTED),
        None => ("件数は未確認".into(), COLOR_MUTED),
    };
    let known = facts.and_then(Option::as_ref);
    let url = format!("https://github.com/{}/issues", repo.full_name);
    let repo_id = repo.id;
    Card {
        title: repo.full_name.clone(),
        is_path: false,
        detail: format!("GitHub の Issue ・ {text}"),
        detail_color,
        badges: issue_badges(known.and_then(|facts| facts.as_ref().ok())),
        border: COLOR_GITHUB,
        links: vec![
            link(("issues-open", index), "開く", cx, move |_, _, cx| {
                cx.open_url(&url)
            }),
            link(("issues-remove", index), "外す", cx, move |v, _, cx| {
                v.edit_cases(|cases| cases.remove_issues(case_id, repo_id), cx)
            }),
        ],
    }
}

fn project_card(
    index: usize,
    case_id: u64,
    project: &ProjectRef,
    cx: &mut Context<MainView>,
) -> Card {
    let url = format!("https://{}/projects/{}", project.space, project.key);
    let (edited, target) = (project.clone(), project.clone());
    Card {
        title: format!("{} {}", project.key, project.name),
        is_path: false,
        detail: format!("Backlog ・ {}", project.space),
        detail_color: COLOR_MUTED,
        badges: usage_badges(&project.usage),
        border: COLOR_BACKLOG,
        links: vec![
            link(("project-open", index), "開く", cx, move |_, _, cx| {
                cx.open_url(&url)
            }),
            link(
                ("project-usage", index),
                "使い方",
                cx,
                move |v, window, cx| v.start_usage(&edited, window, cx),
            ),
            link(("project-remove", index), "外す", cx, move |v, _, cx| {
                v.edit_cases(|cases| cases.remove_project(case_id, &target), cx)
            }),
        ],
    }
}

fn repo_card(index: usize, case: &Case, view: &RepoView, cx: &mut Context<MainView>) -> Card {
    let case_id = case.id;
    let url = format!("https://github.com/{}", view.repo.full_name);
    let target = view.repo.clone();
    let repo_id = view.repo.id;
    let mut links = vec![link(("repo-open", index), "開く", cx, move |_, _, cx| {
        cx.open_url(&url)
    })];
    if !view.locations.is_empty() {
        links.push(link(
            ("repo-folder", index),
            "＋ 作業場所",
            cx,
            move |v, _, cx| v.add_local(target.clone(), cx),
        ));
    }
    links.push(link(
        ("repo-report", index),
        "作業報告",
        cx,
        move |v, _, cx| {
            v.close_forms();
            v.screen.reporting = Some(repo_id);
            cx.notify();
        },
    ));
    links.push(link(
        ("repo-remove", index),
        "外す",
        cx,
        move |v, _, cx| v.edit_cases(|cases| cases.remove_repo(case_id, repo_id), cx),
    ));
    Card {
        title: view.repo.full_name.clone(),
        is_path: false,
        detail: view.detail.clone(),
        detail_color: COLOR_MUTED,
        border: COLOR_GITHUB,
        badges: report_badges(case, repo_id),
        links,
    }
}

fn folder_card(
    id: &str,
    location: &Location,
    info: Option<&LocalInfo>,
    client: (SharedString, u32),
    cx: &mut Context<MainView>,
) -> Card {
    let (detail, detail_color) = match info.map(|info| &info.status) {
        None => ("確認しています…".to_string(), COLOR_MUTED),
        Some(status) => (
            status.message(),
            match status {
                LocalStatus::Ready(state) if state.changes == 0 => COLOR_OK,
                LocalStatus::Ready(_) => COLOR_LINK,
                LocalStatus::WslStopped => COLOR_MUTED,
                LocalStatus::Error(_) => COLOR_NG,
            },
        ),
    };
    // 長いパスは先頭を省くので、WSL かどうかは題に入れず、状態の前に出す
    let (title, detail) = match location {
        Location::Windows { path } => (path.clone(), detail),
        Location::Wsl { path, .. } if detail.starts_with("WSL") => (path.clone(), detail),
        Location::Wsl { path, .. } => (path.clone(), format!("WSL ・ {detail}")),
    };
    let link_id = |name: &str| SharedString::from(format!("folder-{name}-{id}"));
    let (open, recheck, remove) = (location.clone(), location.clone(), location.clone());
    Card {
        title,
        is_path: true,
        detail,
        detail_color,
        border: COLOR_PC,
        badges: vec![client],
        links: vec![
            link(link_id("open"), "開く", cx, move |_, _, cx| {
                cx.open_with_system(&open.windows_path())
            }),
            link(link_id("recheck"), "再確認", cx, move |v, _, cx| {
                v.check_local(recheck.clone(), true, cx);
                v.recheck_client(Place::of(&recheck), cx);
            }),
            link(link_id("remove"), "外す", cx, move |v, _, cx| {
                v.remove_local(&remove, cx)
            }),
        ],
    }
}

fn share_card(
    index: usize,
    case_id: u64,
    share: &str,
    found: Option<bool>,
    cx: &mut Context<MainView>,
) -> Card {
    let (detail, detail_color) = match found {
        None => ("確認しています…", COLOR_MUTED),
        Some(true) => ("共有フォルダ ・ あり", COLOR_OK),
        Some(false) => ("共有フォルダ ・ この PC に見つかりません", COLOR_LINK),
    };
    let (open, remove) = (share.to_string(), share.to_string());
    Card {
        title: share.to_string(),
        is_path: true,
        detail: detail.into(),
        detail_color,
        border: COLOR_PC,
        badges: Vec::new(),
        links: vec![
            link(("share-open", index), "開く", cx, move |_, _, cx| {
                cx.open_with_system(Path::new(&open))
            }),
            link(("share-remove", index), "外す", cx, move |v, _, cx| {
                v.edit_cases(|cases| cases.remove_share(case_id, &remove), cx)
            }),
        ],
    }
}

/// 図の箱
fn map_box(position: &Position, width: f32, card: Card) -> Div {
    let badges = (!card.badges.is_empty()).then(|| {
        let badges = card.badges.into_iter();
        div()
            .flex()
            .flex_wrap()
            .gap(px(BADGE_GAP))
            .py(px(2.))
            .children(badges.map(|(label, color)| badge(label, color)))
    });
    let mut links = div().flex().gap_3().text_xs();
    for link in card.links {
        links = links.child(link);
    }
    div()
        .absolute()
        .left(px(position.x))
        .top(px(position.y))
        .w(px(width))
        .h(px(BOX_HEIGHT))
        .flex()
        .flex_col()
        .justify_center()
        .px_3()
        .overflow_hidden()
        .rounded_md()
        .border_1()
        .border_color(rgb(card.border))
        .bg(rgb(COLOR_INPUT))
        .child(
            div()
                .truncate()
                .when(card.is_path, |title| title.text_ellipsis_start())
                .text_sm()
                .child(SharedString::from(card.title)),
        )
        .child(
            div()
                .truncate()
                .text_xs()
                .text_color(rgb(card.detail_color))
                .child(SharedString::from(card.detail)),
        )
        .children(badges)
        .child(links)
}

/// 図の線を、箱の位置から作る
fn map_lines(
    case: &Case,
    repos: &[RepoView],
    shares: &[String],
    map: &case_map::Map,
) -> Vec<MapLine> {
    let center = BOX_HEIGHT / 2.;
    let between = |left: Position, right: Position, left_y: f32| {
        Curve::between(left, right, map.column_width, (left_y, center))
    };
    let repo_at = |id: u64| {
        let index = case.repos.iter().position(|r| r.id == id)?;
        map.repos.get(index).copied()
    };
    let mut lines = Vec::new();
    // コード ↔ 作業場所（リモートの URL で決まるので、つなぎ替えられない）
    for ((repo, position), folders) in repos.iter().zip(&map.repos).zip(&map.folders) {
        for folder in folders.iter().take(repo.locations.len()) {
            lines.push(MapLine {
                curve: between(*position, *folder, center),
                dashed: false,
                link: None,
            });
        }
    }
    // Issue ↔ コード（同じリポジトリのものなので、つなぎ替えられない）
    let issue_boxes = map.projects.iter().skip(case.projects.len());
    for (repo, position) in case.issue_repos().into_iter().zip(issue_boxes) {
        if let Some(target) = repo_at(repo.id) {
            lines.push(MapLine {
                curve: between(*position, target, center),
                dashed: false,
                link: None,
            });
        }
    }
    for link in &case.project_links {
        let project = case.projects.iter().position(|p| link.is_of(p));
        if let (Some(project), Some(repo)) = (project, repo_at(link.repo_id)) {
            lines.push(MapLine {
                curve: between(map.projects[project], repo, center),
                dashed: false,
                link: Some(Link::Project(link.clone())),
            });
        }
    }
    for link in &case.share_links {
        let share = shares.iter().position(|s| *s == link.share);
        if let (Some(share), Some(repo)) = (share, repo_at(link.repo_id)) {
            lines.push(MapLine {
                curve: between(repo, map.shares[share], SHARE_LINE_Y),
                dashed: true,
                link: Some(Link::Share(link.clone())),
            });
        }
    }
    lines
}

fn paint_curve(
    curve: &Curve,
    dashed: bool,
    width: f32,
    color: u32,
    origin: Point<Pixels>,
    window: &mut Window,
) {
    let at = |position: Position| origin + point(px(position.x), px(position.y));
    let mut path = PathBuilder::stroke(px(width));
    if dashed {
        path = path.dash_array(&[px(4.), px(4.)]);
    }
    let (a, b) = curve.controls();
    path.move_to(at(curve.start));
    path.cubic_bezier_to(at(curve.end), at(a), at(b));
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(color));
    }
}

/// ドラッグできるようにする。`on_start` には、つかんだ要素の左上からマウスまでの距離を渡す
fn draggable(
    element: Stateful<Div>,
    item: Item,
    placed: bool,
    cx: &mut Context<MainView>,
    on_start: impl Fn(Point<Pixels>, &Window) + 'static,
) -> Stateful<Div> {
    let view = cx.weak_entity();
    element.on_drag(
        Dragged { item, placed },
        move |dragged, offset, window, cx| {
            on_start(offset, window);
            view.update(cx, |view, cx| view.drag_started(&dragged.item, cx))
                .ok();
            cx.new(|_| DragLabel::new(&dragged.item, offset))
        },
    )
}

/// エクスプローラーなどから落としたフォルダを、`repo` のものとして受ける
fn takes_folders(card: Div, repo: RepoRef, cx: &mut Context<MainView>) -> Div {
    card.drag_over::<ExternalPaths>(|style, _, _, _| style.bg(rgb(COLOR_OVER)))
        .on_drop(cx.listener(move |view, paths: &ExternalPaths, _, cx| {
            view.dropped_folders(paths, Some(repo.clone()), cx)
        }))
}

/// 文字だけの小さなボタン
pub fn link(
    id: impl Into<ElementId>,
    label: &'static str,
    cx: &mut Context<MainView>,
    on_click: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .text_xs()
        .text_color(rgb(COLOR_FOCUS))
        .cursor_pointer()
        .hover(|s| s.text_color(rgb(COLOR_TEXT)))
        .child(label)
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            // 箱の中にあるとき、箱を押したことにしない
            cx.stop_propagation();
            on_click(view, window, cx)
        }))
}

/// リポジトリの作業報告のもとにするものを選ぶ欄（押すとすぐに決まる）
fn report_form(case: &Case, repo: &RepoRef, cx: &mut Context<MainView>) -> Div {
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
    let mut chips = div().flex().flex_wrap().gap_2();
    for (i, (label, basis)) in backlogs.chain(others).enumerate() {
        let repo_id = repo.id;
        chips = chips.child(
            chip(("report-basis", i), label, basis.as_ref() == current).on_click(cx.listener(
                move |view, _: &ClickEvent, _, cx| view.choose_report(repo_id, basis.clone(), cx),
            )),
        );
    }
    form_box()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(format!(
                            "{} の作業報告は、何をもとにしますか？",
                            repo.full_name
                        ))),
                )
                .child(button("report-cancel", "やめる", cx, |v, cx| {
                    v.screen.reporting = None;
                    cx.notify();
                })),
        )
        .child(chips)
}

/// リポジトリの運用を選ぶ欄。押すとすぐに決まり、既定のものを選ぶと「決めていない」に戻る
fn workflow_form(repo_id: u64, plan: &Plan, cx: &mut Context<MainView>) -> Div {
    let problems = plan.problems.iter().map(|problem| {
        div()
            .text_xs()
            .text_color(rgb(COLOR_LINK))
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
            cx,
            move |view, value, cx| {
                view.change_workflow(repo_id, |w| w.integration = value, cx);
            },
        ))
        .child(choice_row(
            "マージ先",
            ("workflow-target", repo_id),
            &plan.targets,
            cx,
            move |view, value, cx| view.change_workflow(repo_id, |w| w.target = value, cx),
        ))
        .children((!plan.methods.is_empty()).then(|| {
            choice_row(
                "マージの方法",
                ("workflow-method", repo_id),
                &plan.methods,
                cx,
                move |view, value, cx| view.change_workflow(repo_id, |w| w.method = value, cx),
            )
        }))
        .children(problems)
}

/// 選ぶ札を並べた 1 行。選べないものは薄く出し、下に理由を書く。
/// `choose` には、既定のものを選んだときは None を渡す
fn choice_row<T: Clone + 'static>(
    label: &'static str,
    (name, repo_id): (&'static str, u64),
    choices: &[Choice<T>],
    cx: &mut Context<MainView>,
    choose: impl Fn(&mut MainView, Option<T>, &mut Context<MainView>) + Clone + 'static,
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
            item = item.on_click(
                cx.listener(move |view, _: &ClickEvent, _, cx| choose(view, value.clone(), cx)),
            );
        }
        chips = chips.child(item);
    }
    let reasons = (!reasons.is_empty()).then(|| {
        div()
            .text_xs()
            .text_color(rgb(COLOR_MUTED))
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
                .text_color(rgb(COLOR_MUTED))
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
                .text_color(rgb(COLOR_NG))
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
                    .text_color(rgb(COLOR_GITHUB))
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
                            .text_color(rgb(COLOR_MUTED))
                            .child(label),
                    )
                    .child(div().flex_1().min_w_0().child(SharedString::from(text)))
            }))
    }))
}

/// 図の上に出す、選ぶ・変えるための欄の枠
fn form_box() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(rgb(COLOR_LINK))
}

/// 押して選ぶ札
fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(if on { COLOR_FOCUS } else { COLOR_MUTED }))
        .bg(rgb(if on { COLOR_OVER } else { COLOR_INPUT }))
        .text_sm()
        .text_color(rgb(if on { COLOR_TEXT } else { COLOR_MUTED }))
        .cursor_pointer()
        .max_w_full()
        .truncate()
        .child(label.into())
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
        .hover(|s| s.bg(rgb(COLOR_PANEL)))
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
                .text_color(rgb(COLOR_MUTED))
                .child(SharedString::from(detail))
        }))
}

fn row_note(text: String) -> Div {
    div()
        .flex_shrink_0()
        .text_xs()
        .text_color(rgb(COLOR_LINK))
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
