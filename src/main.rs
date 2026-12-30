// リリースビルドではコンソール窓を出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backlog;
mod backlog_issues;
mod backlog_oauth;
mod claude_auth;
mod cli;
mod gateway;
mod github_auth;
mod knowledge;
mod links;
mod local_repos;
mod scroll;
mod store;
mod tray;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use backlog::{BacklogStatus, Project};
use backlog_oauth::OAuthApp;
use claude_auth::AuthStatus;
use github_auth::{GithubStatus, Repo};
use gpui::{
    App, Bounds, ClickEvent, ClipboardItem, Context, Div, ElementId, Entity, FocusHandle,
    KeyDownEvent, PathPromptOptions, QuitMode, ScrollEvent, ScrollHandle, SharedString, Stateful,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*, px, rgb,
    size,
};
use gpui_platform::application;
use links::{CARDINALITY, Links, ProjectRef, RepoRef};
use local_repos::{LocalRepos, LocalStatus, Location};
use scroll::Wheel;
use tray::TrayCommand;

const COLOR_BG: u32 = 0x2b2d31;
const COLOR_PANEL: u32 = 0x313338;
const COLOR_TEXT: u32 = 0xffffff;
const COLOR_MUTED: u32 = 0xb5bac1;
const COLOR_OK: u32 = 0x57f287;
const COLOR_NG: u32 = 0xed4245;
const COLOR_BUTTON: u32 = 0x5865f2;
const COLOR_BUTTON_HOVER: u32 = 0x4752c4;
const COLOR_INPUT: u32 = 0x1e1f22;
const COLOR_FOCUS: u32 = 0x00a8fc;
const COLOR_LINK: u32 = 0xf0b232;

/// GitHub 欄の状態
enum GithubState {
    Checking,
    /// ブラウザでのログインを待っている
    LoggingIn {
        code: Option<String>,
    },
    Done(GithubStatus),
}

/// 登録した Backlog のスペース 1 つ
struct BacklogSpace {
    space: String,
    /// 確認結果（None は確認中）
    status: Option<BacklogStatus>,
}

impl BacklogSpace {
    fn is_ok(&self) -> bool {
        self.status.as_ref().is_some_and(BacklogStatus::is_ok)
    }
}

/// Backlog のスペースの追加の状態
enum BacklogAdding {
    Idle,
    /// API キーを確かめている
    CheckingKey,
    /// ブラウザでの許可を待っている（中の値を true にするとやめる）
    WaitingBrowser(Arc<AtomicBool>),
}

/// 関連付けの候補にする Backlog のプロジェクトの状態
enum ProjectList {
    NotLoaded,
    Loading,
    /// スペースごとのプロジェクト一覧（スペースごとに失敗することがある）
    Loaded(Vec<(String, Result<Vec<Project>, String>)>),
}

/// GitHub のリポジトリ一覧の状態
enum RepoList {
    /// まだ取っていない（ログインしていないなど）
    NotLoaded,
    Loading,
    Loaded(Vec<Repo>),
    Failed(String),
}

/// メインウィンドウの中身
struct MainView {
    /// Claude のサブスクの確認結果（None は確認中）
    claude: Option<AuthStatus>,
    github: GithubState,
    /// GitHub でアクセスできるリポジトリ
    repos: RepoList,
    /// 登録した Backlog のスペース（None は一覧を読み込み中、Err は読み込めなかった）
    backlog: Option<Result<Vec<BacklogSpace>, String>>,
    backlog_adding: BacklogAdding,
    /// OAuth の client_id と client_secret を保存してあるか
    oauth_app_saved: bool,
    /// Backlog の入力欄
    space_input: String,
    key_input: String,
    client_id_input: String,
    client_secret_input: String,
    space_focus: FocusHandle,
    key_focus: FocusHandle,
    client_id_focus: FocusHandle,
    client_secret_focus: FocusHandle,
    /// Backlog の入力欄についての注意（入力の誤りなど）
    backlog_note: Option<String>,
    /// リポジトリと Backlog のプロジェクトの関連付け
    links: Links,
    /// 関連付けについての注意（保存できなかったなど）
    link_note: Option<String>,
    /// 関連付ける相手を選んでいるリポジトリ
    linking: Option<RepoRef>,
    /// 関連付けの候補にする Backlog のプロジェクト
    projects: ProjectList,
    /// リポジトリとローカルリポジトリの関連付け
    locals: LocalRepos,
    /// ローカルリポジトリの状態（入っていなければ確認中）
    local_status: HashMap<Location, LocalStatus>,
    /// ホイールで、いま動かしているもの
    wheel: Wheel,
    /// リポジトリ一覧のスクロール位置
    repos_scroll: ScrollHandle,
    /// プロジェクトを選ぶ欄のスクロール位置
    projects_scroll: ScrollHandle,
    /// Claude Code からの接続の待ち受け（Err は始められなかった理由）
    gateway: Result<(), String>,
    /// 登録コマンドをコピーしたときの知らせ
    gateway_note: Option<Result<String, String>>,
    /// ローカルリポジトリについての注意（関連付けられなかったなど）
    local_note: Option<String>,
}

impl MainView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            claude: None,
            github: GithubState::Checking,
            repos: RepoList::NotLoaded,
            backlog: None,
            backlog_adding: BacklogAdding::Idle,
            oauth_app_saved: false,
            space_input: String::new(),
            key_input: String::new(),
            client_id_input: String::new(),
            client_secret_input: String::new(),
            space_focus: cx.focus_handle(),
            key_focus: cx.focus_handle(),
            client_id_focus: cx.focus_handle(),
            client_secret_focus: cx.focus_handle(),
            backlog_note: None,
            links: Links::default(),
            link_note: None,
            linking: None,
            projects: ProjectList::NotLoaded,
            locals: LocalRepos::default(),
            local_status: HashMap::new(),
            local_note: None,
            wheel: Wheel::default(),
            repos_scroll: ScrollHandle::new(),
            projects_scroll: ScrollHandle::new(),
            gateway: gateway::start(),
            gateway_note: None,
        };
        match local_repos::load() {
            Ok(saved) => view.locals = saved,
            Err(e) => view.local_note = Some(e),
        }
        match links::load() {
            Ok(saved) => view.links = saved,
            Err(e) => view.link_note = Some(e),
        }
        // 起動したら、裏でそれぞれにアクセスできるかを確かめる
        view.check_claude(cx);
        view.check_github(cx);
        view.load_backlog(cx);
        view.check_locals(cx);
        view
    }

    /// トレイアイコンのツールチップに出す一覧（Windows の上限 127 文字に収まる長さ）
    fn tray_tooltip(&self) -> String {
        fn mark(ok: Option<bool>) -> &'static str {
            match ok {
                None => "…",
                Some(true) => "✓",
                Some(false) => "✗",
            }
        }
        let claude = self.claude.as_ref().map(AuthStatus::is_ok);
        let github = match &self.github {
            GithubState::Done(status) => Some(status.is_ok()),
            _ => None,
        };
        // Backlog は、登録したスペースが全部使えれば ✓。2 つ以上なら「使える数/登録数」も出す
        let backlog = match &self.backlog {
            Some(Ok(spaces)) if spaces.iter().all(|s| s.status.is_some()) => {
                let ok = spaces.iter().filter(|s| s.is_ok()).count();
                let total = spaces.len();
                let count = if total > 1 {
                    format!(" {ok}/{total}")
                } else {
                    String::new()
                };
                format!("{}{count}", mark(Some(total > 0 && ok == total)))
            }
            Some(Err(_)) => mark(Some(false)).to_string(),
            _ => mark(None).to_string(),
        };
        format!(
            "project-bridge\nClaude {}  GitHub {}  Backlog {}",
            mark(claude),
            mark(github),
            backlog
        )
    }

    /// `work` を裏のスレッドで動かし、終わったら `apply` で画面に反映する
    fn run_in_background<R: Send + 'static>(
        cx: &mut Context<Self>,
        work: impl FnOnce() -> R + Send + 'static,
        apply: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            this.update(cx, |view, cx| {
                apply(view, result, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn check_claude(&mut self, cx: &mut Context<Self>) {
        self.claude = None;
        Self::run_in_background(cx, claude_auth::check, |view, status, _| {
            view.claude = Some(status);
        });
    }

    fn check_github(&mut self, cx: &mut Context<Self>) {
        self.github = GithubState::Checking;
        Self::run_in_background(cx, github_auth::check, |view, status, cx| {
            let logged_in = status.is_ok();
            view.github = GithubState::Done(status);
            // アクセスできると分かったら、リポジトリの一覧も取る
            if logged_in {
                view.load_repos(cx);
            } else {
                view.repos = RepoList::NotLoaded;
            }
        });
    }

    /// アクセスできるリポジトリの一覧を取る
    fn load_repos(&mut self, cx: &mut Context<Self>) {
        self.repos = RepoList::Loading;
        Self::run_in_background(cx, github_auth::list_repos, |view, result, _| {
            view.repos = match result {
                Ok(repos) => RepoList::Loaded(repos),
                Err(e) => RepoList::Failed(e),
            };
        });
        cx.notify();
    }

    /// リポジトリ一覧の表示
    fn repo_list(&self, cx: &mut Context<Self>) -> Div {
        let header_text = match &self.repos {
            RepoList::NotLoaded => return div(),
            RepoList::Loading => "リポジトリの一覧を取っています…".to_string(),
            RepoList::Loaded(repos) => format!("アクセスできるリポジトリ（{} 件）", repos.len()),
            RepoList::Failed(e) => e.clone(),
        };
        let header_color = match &self.repos {
            RepoList::Failed(_) => COLOR_NG,
            _ => COLOR_MUTED,
        };
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .text_color(rgb(header_color))
                    .child(SharedString::from(header_text)),
            )
            .child(button(
                "github-repos-reload",
                "一覧を更新",
                cx,
                |v, cx| {
                    v.load_repos(cx);
                    v.check_locals(cx);
                },
            ));

        let mut container = div().flex().flex_col().gap_2().child(header);
        let RepoList::Loaded(repos) = &self.repos else {
            return container;
        };

        let mut list = div()
            .id("github-repos")
            .flex()
            .flex_col()
            .max_h(px(280.))
            .overflow_y_scroll()
            .track_scroll(&self.repos_scroll)
            .on_scroll(Self::list_wheel("github-repos", &self.repos_scroll, cx))
            .rounded_md()
            .bg(rgb(COLOR_INPUT));
        for (i, repo) in repos.iter().enumerate() {
            let linked: Vec<ProjectRef> = self.links.projects_of(repo.id).cloned().collect();
            let locals: Vec<_> = self
                .locals
                .locations_of(repo.id)
                .map(|location| (location.clone(), self.local_status.get(location).cloned()))
                .collect();
            list = list.child(repo_row(i, repo, &linked, &locals, cx));
        }
        container = container.child(list);
        for note in [&self.link_note, &self.local_note].into_iter().flatten() {
            container = container.child(
                div()
                    .text_color(rgb(COLOR_NG))
                    .child(SharedString::from(note.clone())),
            );
        }
        if let Some(repo) = &self.linking {
            container = container.child(self.project_picker(repo, cx));
        }
        container
    }

    /// 画面の中の一覧でホイールが回されたときの処理。一覧と画面全体の、どちらか一方だけを動かす。
    /// GPUI が一覧の位置を動かしたあとに呼ばれるので、画面全体に任せるときは位置を戻す
    fn list_wheel(
        name: &'static str,
        handle: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
        let handle = handle.clone();
        cx.listener(move |view, event: &ScrollEvent, window, cx| {
            let delta = event.delta.pixel_delta(window.line_height()).y;
            if delta == px(0.) {
                return;
            }
            // 位置は、一番上が 0 で、下に行くほど小さくなる
            let mut before = handle.offset();
            before.y -= delta;
            let can_move = if delta > px(0.) {
                before.y < px(0.)
            } else {
                before.y > -handle.max_offset().y
            };
            if view.wheel.list_takes(name, can_move, Instant::now()) {
                cx.stop_propagation();
            } else {
                handle.set_offset(before);
            }
        })
    }

    /// Claude Code に登録するコマンドをクリップボードに入れる
    fn copy_register_command(&mut self, wsl: bool, cx: &mut Context<Self>) {
        self.gateway_note = Some(gateway::register_command(wsl).map(|command| {
            cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
            let shell = if wsl { "WSL" } else { "PowerShell" };
            format!("コピーしました。{shell} に貼り付けて実行してください: {command}")
        }));
        cx.notify();
    }

    /// Claude Code 連携（MCP）の欄
    fn gateway_section(&self, cx: &mut Context<Self>) -> Div {
        let status = match &self.gateway {
            Ok(()) => (
                "Claude Code からの接続を待っています（ポートは使いません）".to_string(),
                Some(true),
            ),
            Err(e) => (e.clone(), Some(false)),
        };
        let mut section = section("Claude Code 連携（MCP）", status).child(
            div()
                .flex()
                .gap_2()
                .child(button(
                    "gateway-copy",
                    "登録コマンドをコピー（Windows）",
                    cx,
                    |v, cx| v.copy_register_command(false, cx),
                ))
                .child(button(
                    "gateway-copy-wsl",
                    "登録コマンドをコピー（WSL）",
                    cx,
                    |v, cx| v.copy_register_command(true, cx),
                )),
        );
        if let Some(note) = &self.gateway_note {
            let (text, color) = match note {
                Ok(text) => (text, COLOR_MUTED),
                Err(text) => (text, COLOR_NG),
            };
            section = section.child(
                div()
                    .text_xs()
                    .text_color(rgb(color))
                    .child(SharedString::from(text.clone())),
            );
        }
        section
    }

    /// 関連付けたローカルリポジトリの状態をまとめて確かめる（止まっている WSL は起動しない）
    fn check_locals(&mut self, cx: &mut Context<Self>) {
        let locations: Vec<Location> = self.locals.locations().cloned().collect();
        for location in locations {
            self.check_local(location, false, cx);
        }
    }

    fn check_local(&mut self, location: Location, start_wsl: bool, cx: &mut Context<Self>) {
        self.local_status.remove(&location);
        let target = location.clone();
        Self::run_in_background(
            cx,
            move || local_repos::check(&target, start_wsl),
            move |view, status, _| {
                view.local_status.insert(location, status);
            },
        );
        cx.notify();
    }

    /// フォルダを選んでもらい、そのリポジトリのクローンだと確かめられたら関連付ける
    fn add_local(&mut self, repo: RepoRef, cx: &mut Context<Self>) {
        self.local_note = None;
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("関連付ける".into()),
        });
        cx.spawn(async move |this, cx| {
            let folder = match selected.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(e)) => {
                    this.update(cx, |view, cx| {
                        view.local_note = Some(format!("フォルダを選べません（{e}）"));
                        cx.notify();
                    })
                    .ok();
                    None
                }
                // やめた
                _ => None,
            };
            let Some(folder) = folder else { return };
            this.update(cx, |view, cx| {
                view.local_note = Some(format!("{} を確かめています…", folder.display()));
                cx.notify();
                let target = repo.clone();
                Self::run_in_background(
                    cx,
                    move || local_repos::inspect(&target, &folder),
                    move |view, result, cx| match result {
                        Ok(location) => {
                            view.locals.link(repo, location.clone());
                            view.local_note = local_repos::save(&view.locals).err();
                            view.check_local(location, true, cx);
                        }
                        Err(e) => view.local_note = Some(e),
                    },
                );
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// ローカルリポジトリの関連付けを外して保存する（フォルダには触れない）
    fn remove_local(&mut self, location: &Location, cx: &mut Context<Self>) {
        self.locals.unlink(location);
        self.local_status.remove(location);
        self.local_note = local_repos::save(&self.locals).err();
        cx.notify();
    }

    /// リポジトリに関連付ける Backlog のプロジェクトを選び始める
    fn start_linking(&mut self, repo: RepoRef, cx: &mut Context<Self>) {
        self.linking = Some(repo);
        self.link_note = None;
        if matches!(self.projects, ProjectList::NotLoaded) {
            self.load_projects(cx);
        }
        cx.notify();
    }

    fn cancel_linking(&mut self, cx: &mut Context<Self>) {
        self.linking = None;
        cx.notify();
    }

    /// 登録した Backlog のスペースごとに、プロジェクトの一覧を取る
    fn load_projects(&mut self, cx: &mut Context<Self>) {
        let spaces: Vec<String> = match &self.backlog {
            Some(Ok(spaces)) => spaces.iter().map(|s| s.space.clone()).collect(),
            _ => Vec::new(),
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

    /// 選んだプロジェクトと関連付けて保存する
    fn choose_project(&mut self, project: ProjectRef, cx: &mut Context<Self>) {
        if let Some(repo) = self.linking.take() {
            self.links.link(repo, project, CARDINALITY);
            self.save_links();
        }
        cx.notify();
    }

    /// 関連付けを外して保存する
    fn unlink(&mut self, repo_id: u64, project: &ProjectRef, cx: &mut Context<Self>) {
        self.links.unlink(repo_id, project);
        self.save_links();
        cx.notify();
    }

    fn save_links(&mut self) {
        self.link_note = links::save(&self.links).err();
    }

    /// 関連付ける Backlog のプロジェクトを選ぶ欄
    fn project_picker(&self, repo: &RepoRef, cx: &mut Context<Self>) -> Div {
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().child(SharedString::from(format!(
                "「{}」と関連付ける Backlog のプロジェクトを選んでください",
                repo.full_name
            ))))
            .child(button("project-reload", "一覧を更新", cx, |v, cx| {
                v.load_projects(cx)
            }))
            .child(button("project-cancel", "やめる", cx, |v, cx| {
                v.cancel_linking(cx)
            }));
        let mut picker = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(COLOR_LINK))
            .child(header);

        let spaces = match &self.projects {
            ProjectList::NotLoaded | ProjectList::Loading => {
                return picker.child(
                    div()
                        .text_color(rgb(COLOR_MUTED))
                        .child("プロジェクトの一覧を取っています…"),
                );
            }
            ProjectList::Loaded(spaces) => spaces,
        };
        if spaces.is_empty() {
            return picker.child(
                div().text_color(rgb(COLOR_NG)).child(
                    "Backlog のスペースが登録されていません。Backlog の欄で登録してください",
                ),
            );
        }

        let mut list = div()
            .id("project-picker")
            .flex()
            .flex_col()
            .max_h(px(260.))
            .overflow_y_scroll()
            .track_scroll(&self.projects_scroll)
            .on_scroll(Self::list_wheel(
                "project-picker",
                &self.projects_scroll,
                cx,
            ))
            .rounded_md()
            .bg(rgb(COLOR_INPUT));
        let mut index = 0;
        for (space, result) in spaces {
            list = list.child(
                div()
                    .px_3()
                    .pt_2()
                    .text_xs()
                    .text_color(rgb(COLOR_MUTED))
                    .child(SharedString::from(space.clone())),
            );
            let projects = match result {
                Ok(projects) if projects.is_empty() => {
                    list = list.child(
                        div()
                            .px_3()
                            .py_1()
                            .text_color(rgb(COLOR_MUTED))
                            .child("参加しているプロジェクトがありません"),
                    );
                    continue;
                }
                Ok(projects) => projects,
                Err(e) => {
                    list = list.child(
                        div()
                            .px_3()
                            .py_1()
                            .text_color(rgb(COLOR_NG))
                            .child(SharedString::from(e.clone())),
                    );
                    continue;
                }
            };
            for project in projects {
                let project_ref = ProjectRef {
                    space: space.clone(),
                    id: project.id,
                    key: project.project_key.clone(),
                    name: project.name.clone(),
                };
                list = list.child(self.project_row(index, repo, project_ref, cx));
                index += 1;
            }
        }
        picker = picker.child(list);
        picker
    }

    /// プロジェクトを選ぶ欄の 1 行。クリックするとそのプロジェクトと関連付ける
    fn project_row(
        &self,
        index: usize,
        repo: &RepoRef,
        project: ProjectRef,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // いまの関連付け（1:1 のときは、選ぶと付け替えになることを知らせる）
        let others: Vec<&str> = self
            .links
            .repos_of(&project)
            .filter(|r| r.id != repo.id)
            .map(|r| r.full_name.as_str())
            .collect();
        let already = self.links.repos_of(&project).any(|r| r.id == repo.id);
        let note = if already {
            Some("関連付け済み".to_string())
        } else if !others.is_empty() {
            Some(match CARDINALITY {
                links::Cardinality::OneToOne => {
                    format!("{} と関連付け済み。選ぶと付け替えます", others.join("、"))
                }
                links::Cardinality::ManyToMany => format!("{} とも関連付け済み", others.join("、")),
            })
        } else {
            None
        };

        let mut row = div()
            .id(("project-row", index))
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(COLOR_PANEL)))
            .child(badge(project.key.clone(), COLOR_LINK))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(project.name.clone())),
            );
        if let Some(note) = note {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(rgb(COLOR_MUTED))
                    .child(SharedString::from(note)),
            );
        }
        row.on_click(
            cx.listener(move |view, _: &ClickEvent, _, cx| {
                view.choose_project(project.clone(), cx)
            }),
        )
    }

    /// gh でブラウザログインする
    fn login_github(&mut self, cx: &mut Context<Self>) {
        self.github = GithubState::LoggingIn { code: None };
        Self::run_in_background(cx, github_auth::start_login, |view, result, cx| {
            let session = match result {
                Ok(session) => session,
                Err(e) => {
                    view.github = GithubState::Done(GithubStatus::Error(e));
                    return;
                }
            };
            view.github = GithubState::LoggingIn {
                code: Some(session.code.clone()),
            };
            // WebView は使わず、標準ブラウザで開く
            cx.open_url(&session.url);
            Self::run_in_background(
                cx,
                move || session.wait(),
                |view, result, cx| match result {
                    Ok(()) => view.check_github(cx),
                    Err(e) => view.github = GithubState::Done(GithubStatus::Error(e)),
                },
            );
        });
    }

    /// 登録したスペースの一覧を読み、それぞれを確かめる
    fn load_backlog(&mut self, cx: &mut Context<Self>) {
        self.backlog = None;
        Self::run_in_background(cx, backlog::list_spaces, |view, result, cx| match result {
            Ok(spaces) => {
                view.backlog = Some(Ok(spaces
                    .iter()
                    .map(|space| BacklogSpace {
                        space: space.clone(),
                        status: None,
                    })
                    .collect()));
                for space in spaces {
                    view.check_backlog_space(space, cx);
                }
            }
            Err(e) => view.backlog = Some(Err(e)),
        });
        Self::run_in_background(
            cx,
            backlog::load_oauth_app,
            |view, result, _| match result {
                Ok(app) => view.oauth_app_saved = app.is_some(),
                Err(e) => view.backlog_note = Some(e),
            },
        );
    }

    /// 登録した 1 つのスペースを確かめ直す
    fn check_backlog_space(&mut self, space: String, cx: &mut Context<Self>) {
        if let Some(entry) = self.backlog_space_mut(&space) {
            entry.status = None;
        }
        Self::run_in_background(
            cx,
            {
                let space = space.clone();
                move || backlog::check(&space)
            },
            move |view, status, _| {
                if let Some(entry) = view.backlog_space_mut(&space) {
                    entry.status = Some(status);
                }
            },
        );
        cx.notify();
    }

    fn backlog_space_mut(&mut self, space: &str) -> Option<&mut BacklogSpace> {
        match &mut self.backlog {
            Some(Ok(spaces)) => spaces.iter_mut().find(|s| s.space == space),
            _ => None,
        }
    }

    /// 登録したスペースの API キーを入れ直す（追加フォームにスペースを入れる）
    fn edit_backlog_key(&mut self, space: String, cx: &mut Context<Self>) {
        self.backlog_note = Some(format!(
            "{space} の新しい API キーを貼って「登録して確認」を押してください"
        ));
        self.space_input = space;
        self.key_input.clear();
        cx.notify();
    }

    /// スペースの登録を消す
    fn delete_backlog_space(&mut self, space: String, cx: &mut Context<Self>) {
        if let Some(Ok(spaces)) = &mut self.backlog {
            spaces.retain(|s| s.space != space);
        }
        Self::run_in_background(
            cx,
            move || backlog::delete(&space),
            |view, result, _| view.backlog_note = result.err(),
        );
        cx.notify();
    }

    /// 入力された client_id と client_secret。両方とも空なら、保存してあるものを使う（None）
    fn entered_oauth_app(&self) -> Result<Option<OAuthApp>, String> {
        let client_id = self.client_id_input.trim().to_string();
        let client_secret = self.client_secret_input.trim().to_string();
        match (client_id.is_empty(), client_secret.is_empty()) {
            (false, false) => Ok(Some(OAuthApp {
                client_id,
                client_secret,
            })),
            (true, true) if self.oauth_app_saved => Ok(None),
            _ => Err("client_id と client_secret を両方入れてください".into()),
        }
    }

    /// 標準ブラウザで Backlog の許可のページを開き、OAuth で接続する
    fn connect_backlog(&mut self, space: &str, cx: &mut Context<Self>) {
        if !matches!(self.backlog_adding, BacklogAdding::Idle) {
            return;
        }
        let input = backlog::normalize_space(space)
            .and_then(|space| self.entered_oauth_app().map(|app| (space, app)));
        let (space, app) = match input {
            Ok(input) => input,
            Err(e) => {
                self.backlog_note = Some(e);
                cx.notify();
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.backlog_note = None;
        self.backlog_adding = BacklogAdding::WaitingBrowser(cancel.clone());
        Self::run_in_background(
            cx,
            move || {
                let app = match app {
                    Some(app) => app,
                    None => backlog::load_oauth_app()?
                        .ok_or("client_id と client_secret を入れてください")?,
                };
                backlog_oauth::start(&space, app, cancel)
            },
            |view, result, cx| {
                let session = match result {
                    Ok(session) => session,
                    Err(e) => {
                        view.backlog_adding = BacklogAdding::Idle;
                        view.backlog_note = Some(e);
                        return;
                    }
                };
                // WebView は使わず、標準ブラウザで開く
                cx.open_url(&session.url);
                let space = session.space.clone();
                Self::run_in_background(
                    cx,
                    move || backlog::finish_oauth(&session),
                    move |view, result, _| {
                        view.backlog_adding = BacklogAdding::Idle;
                        match result {
                            Ok(status) if status.is_ok() => {
                                view.oauth_app_saved = true;
                                view.client_id_input.clear();
                                view.client_secret_input.clear();
                                view.backlog_added(space, status);
                            }
                            Ok(status) => {
                                view.backlog_note = Some(format!("{space}: {}", status.message()))
                            }
                            Err(e) => view.backlog_note = Some(e),
                        }
                    },
                );
            },
        );
        cx.notify();
    }

    /// ブラウザでの許可を待つのをやめる
    fn cancel_backlog_login(&mut self) {
        if let BacklogAdding::WaitingBrowser(cancel) = &self.backlog_adding {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// 接続できたスペースを一覧に足す（同じスペースがあれば結果を置き換える）
    fn backlog_added(&mut self, space: String, status: BacklogStatus) {
        self.space_input.clear();
        self.key_input.clear();
        if let Some(entry) = self.backlog_space_mut(&space) {
            entry.status = Some(status);
        } else if let Some(Ok(spaces)) = &mut self.backlog {
            spaces.push(BacklogSpace {
                space,
                status: Some(status),
            });
        }
    }

    /// 入力されたスペースの API キー発行ページを標準ブラウザで開く
    fn open_backlog_api_page(&mut self, cx: &mut Context<Self>) {
        match backlog::normalize_space(&self.space_input) {
            Ok(space) => {
                self.backlog_note = None;
                cx.open_url(&backlog::api_settings_url(&space));
            }
            Err(e) => self.backlog_note = Some(e),
        }
        cx.notify();
    }

    /// 入力された API キーを確かめ、使えれば保存する
    fn save_backlog(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.backlog_adding, BacklogAdding::Idle) {
            return;
        }
        let space = match backlog::normalize_space(&self.space_input) {
            Ok(space) => space,
            Err(e) => {
                self.backlog_note = Some(e);
                cx.notify();
                return;
            }
        };
        let api_key = self.key_input.trim().to_string();
        if api_key.is_empty() {
            self.backlog_note = Some("API キーを入れてください".into());
            cx.notify();
            return;
        }
        self.backlog_note = None;
        self.backlog_adding = BacklogAdding::CheckingKey;
        let credentials = backlog::Credentials {
            space: space.clone(),
            api_key,
        };
        Self::run_in_background(
            cx,
            move || {
                let status = backlog::verify(&credentials);
                // 使えると分かったものだけ保存する
                let saved = if status.is_ok() {
                    backlog::save(&credentials)
                } else {
                    Ok(())
                };
                (status, saved)
            },
            move |view, (status, saved), _| {
                view.backlog_adding = BacklogAdding::Idle;
                match saved {
                    Err(e) => view.backlog_note = Some(e),
                    Ok(()) if status.is_ok() => view.backlog_added(space, status),
                    // 使えないキーは登録しない
                    Ok(()) => view.backlog_note = Some(format!("{space}: {}", status.message())),
                }
            },
        );
        cx.notify();
    }

    /// 入力欄でのキー入力（文字・Backspace・Ctrl+V）
    fn on_input_key(field: Field, event: &KeyDownEvent, view: &mut Self, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let text = match field {
            Field::Space => &mut view.space_input,
            Field::ApiKey => &mut view.key_input,
            Field::ClientId => &mut view.client_id_input,
            Field::ClientSecret => &mut view.client_secret_input,
        };
        let m = &keystroke.modifiers;
        if (m.control || m.platform) && keystroke.key == "v" {
            if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                text.push_str(pasted.trim());
            }
        } else if keystroke.key == "backspace" {
            text.pop();
        } else if !m.control
            && !m.platform
            && let Some(ch) = &keystroke.key_char
        {
            text.extend(ch.chars().filter(|c| !c.is_control()));
        } else {
            return;
        }
        cx.notify();
    }

    fn input(
        &self,
        field: Field,
        placeholder: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (value, focus) = match field {
            Field::Space => (self.space_input.clone(), &self.space_focus),
            // API キーは画面に出さない
            // 長いキーでも欄に収まるよう、● は一定の数までにして文字数を添える
            Field::ApiKey => (masked_key(self.key_input.chars().count()), &self.key_focus),
            Field::ClientId => (self.client_id_input.clone(), &self.client_id_focus),
            // client_secret も画面に出さない
            Field::ClientSecret => (
                masked_key(self.client_secret_input.chars().count()),
                &self.client_secret_focus,
            ),
        };
        let focused = focus.is_focused(window);
        let focus_for_click = focus.clone();
        let shown = if value.is_empty() {
            div().text_color(rgb(COLOR_MUTED)).child(placeholder)
        } else {
            div().child(value)
        };

        div()
            .id(field.id())
            .track_focus(focus)
            .flex_1()
            // 中身の長さで欄が広がり、横のボタンが押し出されないようにする
            .min_w_0()
            .overflow_hidden()
            .truncate()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(if focused { COLOR_FOCUS } else { COLOR_INPUT }))
            .bg(rgb(COLOR_INPUT))
            .cursor_text()
            .on_click(move |_, window, cx| window.focus(&focus_for_click, cx))
            .on_key_down(
                cx.listener(move |view, event, _, cx| Self::on_input_key(field, event, view, cx)),
            )
            .child(shown)
    }
}

/// 画面に出す ● の数の上限
const MASK_MAX: usize = 16;

/// API キーの代わりに出す文字列。キーそのものは出さず、長さだけを示す
fn masked_key(len: usize) -> String {
    if len <= MASK_MAX {
        "●".repeat(len)
    } else {
        format!("{}…（{len} 文字）", "●".repeat(MASK_MAX))
    }
}

/// Backlog の入力欄の種類
#[derive(Clone, Copy)]
enum Field {
    Space,
    ApiKey,
    ClientId,
    ClientSecret,
}

impl Field {
    fn id(self) -> &'static str {
        match self {
            Self::Space => "backlog-space",
            Self::ApiKey => "backlog-api-key",
            Self::ClientId => "backlog-client-id",
            Self::ClientSecret => "backlog-client-secret",
        }
    }
}

/// ボタン
fn button(
    id: impl Into<ElementId>,
    label: &'static str,
    cx: &mut Context<MainView>,
    on_click: impl Fn(&mut MainView, &mut Context<MainView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(COLOR_BUTTON))
        .hover(|s| s.bg(rgb(COLOR_BUTTON_HOVER)))
        .cursor_pointer()
        .text_color(rgb(COLOR_TEXT))
        .child(label)
        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
            // 行の中に置いたボタンを押したとき、行のクリック（ブラウザで開くなど）まで起きないようにする
            cx.stop_propagation();
            on_click(view, cx)
        }))
}

/// 登録した Backlog のスペースの 1 行
fn backlog_row(index: usize, entry: &BacklogSpace, cx: &mut Context<MainView>) -> Div {
    let (text, color) = match &entry.status {
        None => ("確認しています…".to_string(), COLOR_MUTED),
        Some(status) if status.is_ok() => (status.message(), COLOR_OK),
        Some(status) => (status.message(), COLOR_NG),
    };
    let mut buttons = div().flex().flex_shrink_0().gap_2();
    let space = entry.space.clone();
    buttons = buttons.child(button(
        ("backlog-recheck", index),
        "再確認",
        cx,
        move |v, cx| v.check_backlog_space(space.clone(), cx),
    ));
    if matches!(entry.status, Some(BacklogStatus::LoginExpired(_))) {
        let space = entry.space.clone();
        buttons = buttons.child(button(
            ("backlog-reconnect", index),
            "接続し直す",
            cx,
            move |v, cx| v.connect_backlog(&space, cx),
        ));
    } else if entry.status.is_some() && !entry.is_ok() {
        let space = entry.space.clone();
        buttons = buttons.child(button(
            ("backlog-edit", index),
            "キーを入れ直す",
            cx,
            move |v, cx| v.edit_backlog_key(space.clone(), cx),
        ));
    }
    let space = entry.space.clone();
    buttons = buttons.child(button(
        ("backlog-delete", index),
        "削除",
        cx,
        move |v, cx| v.delete_backlog_space(space.clone(), cx),
    ));

    div()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .child(SharedString::from(entry.space.clone())),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(rgb(color))
                        .child(SharedString::from(text)),
                ),
        )
        .child(buttons)
}

/// 小さな札（公開・非公開、権限など）
fn badge(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .flex_shrink_0()
        .px_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(color))
        .text_xs()
        .text_color(rgb(color))
        .child(text.into())
}

/// リポジトリの行の中に出す、ローカルリポジトリ 1 つ
fn local_row(
    id: String,
    location: &Location,
    status: Option<&LocalStatus>,
    cx: &mut Context<MainView>,
) -> Div {
    let (text, color) = match status {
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
    let button_id = |name: &str| SharedString::from(format!("local-{name}-{id}"));
    let (open, recheck, remove) = (location.clone(), location.clone(), location.clone());
    div()
        .flex()
        .items_center()
        .gap_2()
        .py_1()
        .text_xs()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(SharedString::from(format!(
                    "ローカル: {}",
                    location.label()
                ))))
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(color))
                        .child(SharedString::from(text)),
                ),
        )
        .child(button(button_id("open"), "開く", cx, move |_, cx| {
            cx.open_with_system(&open.windows_path())
        }))
        .child(button(
            button_id("recheck"),
            "再確認",
            cx,
            move |v, cx| v.check_local(recheck.clone(), true, cx),
        ))
        .child(button(button_id("remove"), "外す", cx, move |v, cx| {
            v.remove_local(&remove, cx)
        }))
}

/// リポジトリ一覧の 1 行。クリックすると標準ブラウザで開く。
/// `linked` はこのリポジトリに関連付けた Backlog のプロジェクト、`locals` はローカルリポジトリとその状態
fn repo_row(
    index: usize,
    repo: &Repo,
    linked: &[ProjectRef],
    locals: &[(Location, Option<LocalStatus>)],
    cx: &mut Context<MainView>,
) -> Stateful<Div> {
    let url = repo.url.clone();
    let mut text = div().flex().flex_col().flex_1().min_w_0().child(
        div()
            .truncate()
            .child(SharedString::from(repo.full_name.clone())),
    );
    if let Some(description) = &repo.description {
        text = text.child(
            div()
                .truncate()
                .text_xs()
                .text_color(rgb(COLOR_MUTED))
                .child(SharedString::from(description.clone())),
        );
    }
    // 関連付けた Backlog のプロジェクト
    for project in linked {
        text = text.child(
            div()
                .truncate()
                .text_xs()
                .text_color(rgb(COLOR_LINK))
                .child(SharedString::from(format!(
                    "Backlog: {} {}（{}）",
                    project.key, project.name, project.space
                ))),
        );
    }

    for (i, (location, status)) in locals.iter().enumerate() {
        text = text.child(local_row(
            format!("{index}-{i}"),
            location,
            status.as_ref(),
            cx,
        ));
    }

    let repo_ref = RepoRef {
        id: repo.id,
        full_name: repo.full_name.clone(),
    };
    let local_ref = repo_ref.clone();
    let mut link_buttons = div().flex().flex_shrink_0().gap_2().child(button(
        ("github-repo-local", index),
        "フォルダを追加",
        cx,
        move |v, cx| v.add_local(local_ref.clone(), cx),
    ));
    if let Some(project) = linked.first().cloned() {
        let repo_id = repo.id;
        link_buttons = link_buttons.child(button(
            ("github-repo-unlink", index),
            "Backlog を解除",
            cx,
            move |v, cx| v.unlink(repo_id, &project, cx),
        ));
    }
    link_buttons = link_buttons.child(button(
        ("github-repo-link", index),
        if linked.is_empty() {
            "Backlog と関連付け"
        } else {
            "Backlog を付け替え"
        },
        cx,
        move |v, cx| v.start_linking(repo_ref.clone(), cx),
    ));

    div()
        .id(("github-repo", index))
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(COLOR_PANEL)))
        .child(text)
        .child(badge(
            if repo.in_org { "組織" } else { "個人" },
            COLOR_MUTED,
        ))
        .child(badge(repo.permission.label(), COLOR_MUTED))
        .child(if repo.private {
            badge("非公開", COLOR_FOCUS)
        } else {
            badge("公開", COLOR_OK)
        })
        .child(link_buttons)
        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.open_url(&url)))
}

/// 1 つのサービスの欄
fn section(title: &'static str, status: (String, Option<bool>)) -> Div {
    let (text, ok) = status;
    let color = match ok {
        None => COLOR_TEXT,
        Some(true) => COLOR_OK,
        Some(false) => COLOR_NG,
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded_lg()
        .bg(rgb(COLOR_PANEL))
        .child(div().text_lg().text_color(rgb(COLOR_MUTED)).child(title))
        .child(div().text_color(rgb(color)).child(SharedString::from(text)))
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Claude
        let claude = match &self.claude {
            None => section("Claude", ("確認しています…".into(), None)),
            Some(status) => section("Claude", (status.message(), Some(status.is_ok()))).child(
                div()
                    .flex()
                    .child(button("claude-recheck", "再確認", cx, |v, cx| {
                        v.check_claude(cx)
                    })),
            ),
        };

        // GitHub
        let github = match &self.github {
            GithubState::Checking => section("GitHub", ("確認しています…".into(), None)),
            GithubState::LoggingIn { code: None } => {
                section("GitHub", ("ログインを始めています…".into(), None))
            }
            GithubState::LoggingIn { code: Some(code) } => section(
                "GitHub",
                (
                    format!(
                        "ブラウザで開いたページにコード {code} を入力してください（クリップボードにコピー済み）"
                    ),
                    None,
                ),
            ),
            GithubState::Done(status) => {
                let mut buttons = div().flex().gap_2();
                if status.can_login() {
                    buttons = buttons.child(button(
                        "github-login",
                        "ブラウザでログイン",
                        cx,
                        |v, cx| v.login_github(cx),
                    ));
                }
                buttons = buttons.child(button("github-recheck", "再確認", cx, |v, cx| {
                    v.check_github(cx)
                }));
                section("GitHub", (status.message(), Some(status.is_ok())))
                    .child(buttons)
                    .child(self.repo_list(cx))
            }
        };

        // Backlog
        let backlog_summary = match &self.backlog {
            None => ("確認しています…".to_string(), None),
            Some(Err(e)) => (e.clone(), Some(false)),
            Some(Ok(spaces)) if spaces.is_empty() => (
                "スペースが登録されていません。下から追加してください".to_string(),
                Some(false),
            ),
            Some(Ok(spaces)) => {
                let checking = spaces.iter().any(|s| s.status.is_none());
                let ok = spaces.iter().filter(|s| s.is_ok()).count();
                let text = format!(
                    "{} 個のスペースを登録しています（アクセスできるのは {ok} 個）",
                    spaces.len()
                );
                (text, (!checking).then_some(ok == spaces.len()))
            }
        };
        let mut backlog = section("Backlog", backlog_summary);
        if let Some(Ok(spaces)) = &self.backlog
            && !spaces.is_empty()
        {
            let mut list = div().flex().flex_col().rounded_md().bg(rgb(COLOR_INPUT));
            for (i, entry) in spaces.iter().enumerate() {
                list = list.child(backlog_row(i, entry, cx));
            }
            backlog = backlog.child(list);
        }
        let row = |label: &'static str| {
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(div().w(px(110.)).flex_shrink_0().child(label))
        };
        let heading = |text: String| {
            div()
                .pt_2()
                .text_color(rgb(COLOR_MUTED))
                .child(SharedString::from(text))
        };
        let (id_hint, secret_hint) = if self.oauth_app_saved {
            (
                "保存済み（変えるときだけ入れる）",
                "保存済み（変えるときだけ入れる）",
            )
        } else {
            (
                "クリックして Ctrl+V で貼り付け",
                "クリックして Ctrl+V で貼り付け",
            )
        };
        backlog = backlog
            .child(heading(
                "スペースを追加（登録済みのスペースを入れると接続し直します）".into(),
            ))
            .child(row("スペース").child(self.input(
                Field::Space,
                "example.backlog.jp",
                window,
                cx,
            )))
            .child(heading(format!(
                "ブラウザでログイン（OAuth）　リダイレクト先: {}",
                backlog_oauth::REDIRECT_URI
            )))
            .child(row("client_id").child(self.input(Field::ClientId, id_hint, window, cx)))
            .child(
                row("client_secret")
                    .child(self.input(Field::ClientSecret, secret_hint, window, cx))
                    .child(button("backlog-connect", "接続", cx, |v, cx| {
                        let space = v.space_input.clone();
                        v.connect_backlog(&space, cx)
                    })),
            )
            .child(heading("または API キーで登録".into()))
            .child(
                row("API キー")
                    .child(self.input(Field::ApiKey, "クリックして Ctrl+V で貼り付け", window, cx))
                    .child(button(
                        "backlog-open-api",
                        "API キーを発行",
                        cx,
                        |v, cx| v.open_backlog_api_page(cx),
                    ))
                    .child(button("backlog-save", "登録して確認", cx, |v, cx| {
                        v.save_backlog(cx)
                    })),
            );
        match &self.backlog_adding {
            BacklogAdding::Idle => {}
            BacklogAdding::CheckingKey => {
                backlog = backlog.child(div().child("API キーを確かめています…"));
            }
            BacklogAdding::WaitingBrowser(_) => {
                backlog = backlog.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child("ブラウザで開いたページで許可してください…")
                        .child(button("backlog-cancel", "やめる", cx, |v, _| {
                            v.cancel_backlog_login()
                        })),
                );
            }
        }
        if let Some(note) = &self.backlog_note {
            backlog = backlog.child(
                div()
                    .text_color(rgb(COLOR_NG))
                    .child(SharedString::from(note.clone())),
            );
        }

        // 中身がウィンドウより長くなったら、全体をスクロールできるようにする
        div()
            .id("root")
            .overflow_y_scroll()
            // 一覧が受け持ったホイールは、ここまで届かない
            .on_scroll(
                cx.listener(|view, _: &ScrollEvent, _, _| view.wheel.page_scrolled(Instant::now())),
            )
            .flex()
            .flex_col()
            .gap_4()
            .size_full()
            .p_6()
            .bg(rgb(COLOR_BG))
            .text_color(rgb(COLOR_TEXT))
            .child(claude)
            .child(self.gateway_section(cx))
            .child(github)
            .child(backlog)
    }
}

fn main() {
    application().run(|cx: &mut App| {
        // 画面の状態はウィンドウとは別に持ち続ける（ウィンドウを閉じてもトレイに常駐し、
        // 開き直したときに同じ状態を出すため）。起動時の確認もここで始まる
        let view = cx.new(MainView::new);
        let window: Rc<RefCell<Option<WindowHandle<MainView>>>> = Rc::default();

        // タスクトレイに常駐する。ウィンドウを閉じてもアプリは終えず、トレイの「終了」で終える
        match tray::install(&view.read(cx).tray_tooltip()) {
            Ok((tray_icon, commands)) => {
                // GPUI は Windows では最後のウィンドウを閉じると終わるので、トレイの「終了」でだけ終えるようにする
                cx.set_quit_mode(QuitMode::Explicit);

                // 確認結果が変わったら、ツールチップを書き換える
                cx.observe(&view, move |view, cx| {
                    let _ = tray_icon.set_tooltip(Some(view.read(cx).tray_tooltip()));
                })
                .detach();

                let view = view.clone();
                let window = window.clone();
                cx.spawn(async move |cx| {
                    while let Ok(command) = commands.recv().await {
                        cx.update(|cx| match command {
                            TrayCommand::ShowWindow => show_window(&view, &window, cx),
                            TrayCommand::Quit => cx.quit(),
                        });
                    }
                })
                .detach();
            }
            Err(e) => {
                // トレイが使えないときは、GPUI の既定どおり最後のウィンドウを閉じたら終える
                eprintln!("タスクトレイにアイコンを出せません: {e}");
            }
        }

        show_window(&view, &window, cx);
    });
}

/// ウィンドウを出す。開いていれば前に出し、閉じていれば開き直す
fn show_window(
    view: &Entity<MainView>,
    window: &Rc<RefCell<Option<WindowHandle<MainView>>>>,
    cx: &mut App,
) {
    let opened = *window.borrow();
    if let Some(handle) = opened
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        cx.activate(true);
        return;
    }

    let bounds = Bounds::centered(None, size(px(820.), px(760.)), cx);
    let view = view.clone();
    let task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("project-bridge".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |_, _| view,
    );
    let window = window.clone();
    cx.spawn(async move |_| match task.await {
        Ok(handle) => *window.borrow_mut() = Some(handle),
        Err(e) => eprintln!("ウィンドウを開けません: {e}"),
    })
    .detach();
    cx.activate(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_key_and_caps_length() {
        assert_eq!(masked_key(0), "");
        assert_eq!(masked_key(3), "●●●");
        assert_eq!(masked_key(MASK_MAX), "●".repeat(MASK_MAX));
        assert_eq!(
            masked_key(64),
            format!("{}…（64 文字）", "●".repeat(MASK_MAX))
        );
    }
}
