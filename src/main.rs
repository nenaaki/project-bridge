// リリースビルドではコンソール窓を出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backlog;
mod backlog_issues;
mod backlog_oauth;
mod case_drag;
mod case_map;
mod case_view;
mod cases;
mod claude_auth;
mod claude_clients;
mod cli;
mod gateway;
mod github_api;
mod github_auth;
mod github_issues;
mod github_rules;
mod knowledge;
mod local_repos;
mod project_usage;
mod scroll;
mod store;
mod text_input;
mod tray;
mod workflow;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use backlog::{BacklogStatus, Project};
use backlog_oauth::OAuthApp;
use case_view::{CaseScreen, Picking};
use cases::{Cases, RepoRef};
use claude_auth::AuthStatus;
use claude_clients::{ClientStatus, Place};
use github_auth::{GithubStatus, Repo};
use github_issues::IssueFacts;
use github_rules::RepoRules;
use gpui::{
    App, Bounds, ClickEvent, ClipboardItem, Context, Div, ElementId, Entity, FocusHandle,
    KeyDownEvent, PathPromptOptions, QuitMode, ScrollEvent, ScrollHandle, SharedString, Stateful,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*, px, rgb,
    size,
};
use gpui_platform::application;
use local_repos::{LocalRepos, LocalStatus, Location};
use scroll::Wheel;
use text_input::TextInput;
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

/// 案件に入れる候補にする Backlog のプロジェクトの状態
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
    /// GitHub でアクセスできるリポジトリ（案件に入れる候補）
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
    /// 案件
    cases: Cases,
    /// 案件か作業場所のファイルを読めなかった（上書きしないよう、変更を止める）
    cases_broken: bool,
    /// 案件の画面の状態
    screen: CaseScreen,
    /// 接続の設定の画面を出しているか（false なら案件の画面）
    show_settings: bool,
    /// 案件の名前の入力欄
    name_input: Entity<TextInput>,
    /// 選ぶ欄の絞り込みの入力欄
    filter_input: Entity<TextInput>,
    /// Backlog のプロジェクトの使い方のメモ
    note_input: Entity<TextInput>,
    /// 共有フォルダがこの PC にあるか（入っていなければ確認中）
    share_found: HashMap<String, bool>,
    /// 共有フォルダを確かめた回数（後から届いた古い結果を捨てるため）
    share_check: u64,
    /// 案件に入れる候補にする Backlog のプロジェクト
    projects: ProjectList,
    /// リポジトリとローカルリポジトリの関連付け
    locals: LocalRepos,
    /// ローカルリポジトリの状態（入っていなければ確認中）
    local_info: HashMap<Location, LocalInfo>,
    /// GitHub のブランチと PR のルール（リポジトリの ID ごと。None なら確認中）
    rules: HashMap<u64, Option<Result<RepoRules, String>>>,
    /// タスク管理に使う GitHub の Issue の事実（リポジトリの ID ごと。None なら確認中）
    issues: HashMap<u64, Option<Result<IssueFacts, String>>>,
    /// ホイールで、いま動かしているもの
    wheel: Wheel,
    /// 選ぶ欄のスクロール位置
    picker_scroll: ScrollHandle,
    /// Claude Code からの接続の待ち受け（Err は始められなかった理由）
    gateway: Result<(), String>,
    /// 登録コマンドをコピーしたときの知らせ
    gateway_note: Option<Result<String, String>>,
    /// この PC の Claude Code ごとの、使えるかの確認（None なら確認中）
    clients: Vec<(Place, Option<ClientStatus>)>,
}

/// ローカルリポジトリについて確かめたこと
struct LocalInfo {
    status: LocalStatus,
    /// ナレッジの要約（中を見られなかったときは None）
    knowledge: Option<Result<Option<knowledge::Summary>, String>>,
}

impl LocalInfo {
    /// UI スレッドでは呼ばない
    fn check(location: &Location, start_wsl: bool) -> Self {
        let status = local_repos::check(location, start_wsl);
        let knowledge =
            matches!(status, LocalStatus::Ready(_)).then(|| knowledge::summary(location));
        Self { status, knowledge }
    }
}

impl MainView {
    fn new(cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| TextInput::new("案件の名前", cx));
        cx.subscribe(&name_input, |view, _, event, cx| {
            view.on_name_input(event, cx)
        })
        .detach();
        let filter_input = cx.new(|cx| TextInput::new("名前で絞り込む", cx));
        cx.subscribe(&filter_input, |view, _, event, cx| {
            view.on_filter_input(event, cx)
        })
        .detach();
        let note_input = cx.new(|cx| TextInput::new("メモ（例: 仕様の質問はここに集める）", cx));
        cx.subscribe(&note_input, |view, _, event, cx| {
            view.on_note_input(event, cx)
        })
        .detach();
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
            cases: Cases::default(),
            cases_broken: false,
            screen: CaseScreen::default(),
            show_settings: false,
            name_input,
            filter_input,
            note_input,
            share_found: HashMap::new(),
            share_check: 0,
            projects: ProjectList::NotLoaded,
            locals: LocalRepos::default(),
            local_info: HashMap::new(),
            rules: HashMap::new(),
            issues: HashMap::new(),
            wheel: Wheel::default(),
            picker_scroll: ScrollHandle::new(),
            gateway: gateway::start(),
            gateway_note: None,
            clients: Vec::new(),
        };
        let locals = local_repos::load();
        let known: Result<Vec<RepoRef>, String> = locals
            .as_ref()
            .map(|locals| locals.repos().cloned().collect())
            .map_err(Clone::clone);
        // ローカルの関連付けを読めないうちに移すと、案件が欠けたまま保存されるので、そのときは移さない
        match known.and_then(cases::load_or_migrate) {
            Ok(saved) => view.cases = saved,
            Err(e) => {
                view.cases_broken = true;
                view.screen.note = Some(e);
            }
        }
        if let Ok(saved) = locals {
            view.locals = saved;
        }
        // 起動したら、裏でそれぞれにアクセスできるかを確かめる
        view.check_claude(cx);
        view.check_clients(cx);
        view.check_github(cx);
        view.load_backlog(cx);
        view.check_locals(cx);
        view.check_shares(cx);
        view
    }

    /// トレイアイコンのツールチップに出す一覧（Windows の上限 127 文字に収まる長さ）
    fn tray_tooltip(&self) -> String {
        let states = self.service_states().map(|(name, ok)| {
            // Backlog のスペースが 2 つ以上なら「使える数/登録数」も出す
            let count = match &self.backlog {
                Some(Ok(spaces)) if name == "Backlog" && ok.is_some() && spaces.len() > 1 => {
                    let ok = spaces.iter().filter(|s| s.is_ok()).count();
                    format!(" {ok}/{}", spaces.len())
                }
                _ => String::new(),
            };
            format!("{name} {}{count}", mark(ok))
        });
        format!("project-bridge\n{}", states.join("  "))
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

    /// この PC の Claude Code から使えるかをまとめて確かめる（止まっている WSL は起動しない）
    fn check_clients(&mut self, cx: &mut Context<Self>) {
        Self::run_in_background(cx, claude_clients::places, |view, places, cx| {
            let mut old = std::mem::take(&mut view.clients);
            for place in places {
                let index = old.iter().position(|(p, _)| *p == place);
                let status = index.and_then(|i| old.swap_remove(i).1);
                view.clients.push((place.clone(), status));
                view.check_client(place, false, cx);
            }
        });
    }

    /// 利用者の操作で確かめ直す（止まっている WSL は起動する）
    fn recheck_client(&mut self, place: Place, cx: &mut Context<Self>) {
        if let Some((_, status)) = self.clients.iter_mut().find(|(p, _)| *p == place) {
            *status = None;
        }
        self.check_client(place, true, cx);
        cx.notify();
    }

    fn check_client(&mut self, place: Place, start_wsl: bool, cx: &mut Context<Self>) {
        let target = place.clone();
        Self::run_in_background(
            cx,
            move || claude_clients::check(&target, start_wsl),
            move |view, status, _| {
                let Some((_, current)) = view.clients.iter_mut().find(|(p, _)| *p == place) else {
                    return;
                };
                // WSL は使わないとすぐ止まるので、前に確かめた結果があれば残す
                if status != ClientStatus::WslStopped || current.is_none() {
                    *current = Some(status);
                }
            },
        );
    }

    fn check_github(&mut self, cx: &mut Context<Self>) {
        self.github = GithubState::Checking;
        Self::run_in_background(cx, github_auth::check, |view, status, cx| {
            let logged_in = status.is_ok();
            view.github = GithubState::Done(status);
            // アクセスできると分かったら、リポジトリの一覧も取る
            if logged_in {
                view.load_repos(cx);
                view.load_github(cx);
            } else {
                view.repos = RepoList::NotLoaded;
            }
        });
    }

    /// GitHub にアクセスできると確かめられたか
    fn github_ready(&self) -> bool {
        matches!(&self.github, GithubState::Done(status) if status.is_ok())
    }

    /// いまの案件について GitHub から読むもののうち、まだ読んでいないものを読む
    fn load_github(&mut self, cx: &mut Context<Self>) {
        self.load_rules(cx);
        self.load_issues(cx);
    }

    /// いまの案件のタスク管理に使う Issue の数などを読む
    fn load_issues(&mut self, cx: &mut Context<Self>) {
        if !self.github_ready() {
            return;
        }
        let repos: Vec<RepoRef> = self
            .current_case()
            .map(|case| case.issue_repos().into_iter().cloned().collect())
            .unwrap_or_default();
        for repo in repos {
            if self.issues.contains_key(&repo.id) {
                continue;
            }
            self.issues.insert(repo.id, None);
            Self::run_in_background(
                cx,
                move || github_issues::facts(&repo.full_name),
                move |view, result, _| {
                    view.issues.insert(repo.id, Some(result));
                },
            );
        }
    }

    /// いまの案件のリポジトリのうち、まだ読んでいないものの、ブランチと PR のルールを読む
    fn load_rules(&mut self, cx: &mut Context<Self>) {
        if !self.github_ready() {
            return;
        }
        let repos: Vec<(RepoRef, Option<String>)> = self
            .current_case()
            .iter()
            .flat_map(|case| {
                let repos = case.repos.iter();
                repos.map(|r| (r.clone(), case.workflow(r.id).target))
            })
            .collect();
        for (repo, target) in repos {
            if self.rules.contains_key(&repo.id) {
                continue;
            }
            self.rules.insert(repo.id, None);
            Self::run_in_background(
                cx,
                move || github_rules::read(&repo.full_name, target.as_deref()),
                move |view, result, _| {
                    view.rules.insert(repo.id, Some(result));
                },
            );
        }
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
        section = section.child(self.clients_list(cx));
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

    /// この PC の Claude Code（Windows と WSL ごと）から使えるかの一覧
    fn clients_list(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap_1().text_sm();
        for (i, (place, status)) in self.clients.iter().enumerate() {
            let (text, color) = match status {
                None => ("確認しています…".to_string(), COLOR_MUTED),
                Some(status) => (status.message(), client_color(status)),
            };
            let place = place.clone();
            let recheck = status.is_some().then(|| {
                case_view::link(
                    ("client-check", i),
                    "確かめる",
                    cx,
                    move |view, _, cx| view.recheck_client(place.clone(), cx),
                )
            });
            list = list.child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div()
                            .w(px(150.))
                            .flex_shrink_0()
                            .truncate()
                            .child(SharedString::from(self.clients[i].0.label())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(color))
                            .child(SharedString::from(text)),
                    )
                    .children(recheck),
            );
        }
        list
    }

    /// 関連付けたローカルリポジトリの状態をまとめて確かめる（止まっている WSL は起動しない）
    fn check_locals(&mut self, cx: &mut Context<Self>) {
        let locations: Vec<Location> = self.locals.locations().cloned().collect();
        for location in locations {
            self.check_local(location, false, cx);
        }
    }

    fn check_local(&mut self, location: Location, start_wsl: bool, cx: &mut Context<Self>) {
        self.local_info.remove(&location);
        let target = location.clone();
        Self::run_in_background(
            cx,
            move || LocalInfo::check(&target, start_wsl),
            move |view, info, _| {
                view.local_info.insert(location, info);
            },
        );
        cx.notify();
    }

    /// フォルダを選んでもらい、そのリポジトリのクローンだと確かめられたら関連付ける
    fn add_local(&mut self, repo: RepoRef, cx: &mut Context<Self>) {
        if self.refuse_when_broken(cx) {
            return;
        }
        self.screen.note = None;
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
                        view.screen.note = Some(format!("フォルダを選べません（{e}）"));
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
                view.screen.note = Some(format!("{} を確かめています…", folder.display()));
                cx.notify();
                let target = repo.clone();
                Self::run_in_background(
                    cx,
                    move || local_repos::inspect(&target, &folder),
                    move |view, result, cx| match result {
                        Ok(location) => view.link_local(repo, location, cx),
                        Err(e) => view.screen.note = Some(e),
                    },
                );
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// 確かめ終わった作業場所を登録して保存する
    fn link_local(&mut self, repo: RepoRef, location: Location, cx: &mut Context<Self>) {
        self.locals.link(repo, location.clone());
        self.screen.note = local_repos::save(&self.locals).err();
        self.check_local(location, true, cx);
    }

    /// ローカルリポジトリの関連付けを外して保存する（フォルダには触れない）
    fn remove_local(&mut self, location: &Location, cx: &mut Context<Self>) {
        if self.refuse_when_broken(cx) {
            return;
        }
        self.locals.unlink(location);
        self.local_info.remove(location);
        self.screen.note = local_repos::save(&self.locals).err();
        cx.notify();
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
        Self::run_in_background(cx, backlog::list_spaces, |view, result, cx| {
            match result {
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
            }
            // 読み終える前にプロジェクトを選び始めていたら、待たせていた一覧を取る
            if view.screen.picking == Some(Picking::Project) {
                view.load_projects(cx);
            }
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

/// 使えるかどうかの印（None は確認中）
fn mark(ok: Option<bool>) -> &'static str {
    match ok {
        None => "…",
        Some(true) => "✓",
        Some(false) => "✗",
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
    button_with_window(id, label, cx, move |view, _, cx| on_click(view, cx))
}

/// ボタン（キー入力の行き先を変えるなど、ウィンドウを使うもの）
fn button_with_window(
    id: impl Into<ElementId>,
    label: &'static str,
    cx: &mut Context<MainView>,
    on_click: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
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
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| on_click(view, window, cx)))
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
        // 箱より長いものは、後ろを省く
        .max_w_full()
        .truncate()
        .px_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(color))
        .text_xs()
        .text_color(rgb(color))
        .child(text.into())
}

/// Claude Code から使えるかの色
fn client_color(status: &ClientStatus) -> u32 {
    match status.is_ok() {
        Some(true) => COLOR_OK,
        Some(false) => COLOR_NG,
        None => COLOR_MUTED,
    }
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

impl MainView {
    /// サービスごとに使えるか（None は確認中）
    fn service_states(&self) -> [(&'static str, Option<bool>); 3] {
        let github = match &self.github {
            GithubState::Done(status) => Some(status.is_ok()),
            _ => None,
        };
        // Backlog は、登録したスペースが全部使えれば使えるとする
        let backlog = match &self.backlog {
            Some(Ok(spaces)) if spaces.iter().all(|s| s.status.is_some()) => {
                Some(!spaces.is_empty() && spaces.iter().all(BacklogSpace::is_ok))
            }
            Some(Err(_)) => Some(false),
            _ => None,
        };
        [
            ("Claude", self.claude.as_ref().map(AuthStatus::is_ok)),
            ("GitHub", github),
            ("Backlog", backlog),
        ]
    }

    /// 画面の一番上。サービスの状態と、画面の切り替え
    fn top_bar(&self, cx: &mut Context<Self>) -> Div {
        let mut states = div().flex().flex_1().gap_4();
        for (name, ok) in self.service_states() {
            let color = match ok {
                None => COLOR_MUTED,
                Some(true) => COLOR_OK,
                Some(false) => COLOR_NG,
            };
            states = states.child(
                div()
                    .text_color(rgb(color))
                    .child(SharedString::from(format!("{name} {}", mark(ok)))),
            );
        }
        if self.gateway.is_err() {
            states = states.child(div().text_color(rgb(COLOR_NG)).child("Claude Code 連携 ✗"));
        }
        let label = if self.show_settings {
            "案件に戻る"
        } else {
            "接続の設定"
        };
        div().flex().items_center().child(states).child(button(
            "toggle-settings",
            label,
            cx,
            |v, cx| {
                v.show_settings = !v.show_settings;
                // 登録したあとに開き直したとき、いまの状態が出るようにする
                if v.show_settings {
                    v.check_clients(cx);
                }
                cx.notify();
            },
        ))
    }

    /// 接続の設定の画面（サービスへのログインと、Claude Code への登録）
    fn settings_screen(&self, window: &Window, cx: &mut Context<Self>) -> Div {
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
                section("GitHub", (status.message(), Some(status.is_ok()))).child(buttons)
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

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(claude)
            .child(self.gateway_section(cx))
            .child(github)
            .child(backlog)
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.screen.dragging = None;
        }
        let content = if self.show_settings {
            self.settings_screen(window, cx)
        } else {
            self.case_screen(window, cx)
        };
        // 中身がウィンドウより長くなったら、全体をスクロールできるようにする
        div()
            .id("root")
            .overflow_y_scroll()
            // 一覧が受け持ったホイールは、ここまで届かない
            .on_scroll(cx.listener(|view, _: &ScrollEvent, _, _| view.page_scrolled()))
            .flex()
            .flex_col()
            .gap_4()
            .size_full()
            .p_6()
            .bg(rgb(COLOR_BG))
            .text_color(rgb(COLOR_TEXT))
            .child(self.top_bar(cx))
            .child(content)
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

    let bounds = Bounds::centered(None, size(px(960.), px(760.)), cx);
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
