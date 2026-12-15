// リリースビルドではコンソール窓を出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backlog;
mod claude_auth;
mod cli;
mod github_auth;
mod tray;

use std::cell::RefCell;
use std::rc::Rc;

use backlog::BacklogStatus;
use claude_auth::AuthStatus;
use github_auth::{GithubStatus, Repo};
use gpui::{
    App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, KeyDownEvent, QuitMode,
    SharedString, Stateful, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions,
    div, prelude::*, px, rgb, size,
};
use gpui_platform::application;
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

/// GitHub 欄の状態
enum GithubState {
    Checking,
    /// ブラウザでのログインを待っている
    LoggingIn {
        code: Option<String>,
    },
    Done(GithubStatus),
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
    /// Backlog の確認結果（None は確認中）
    backlog: Option<BacklogStatus>,
    /// Backlog の入力欄
    space_input: String,
    key_input: String,
    space_focus: FocusHandle,
    key_focus: FocusHandle,
    /// Backlog の入力欄についての注意（入力の誤りなど）
    backlog_note: Option<String>,
}

impl MainView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            claude: None,
            github: GithubState::Checking,
            repos: RepoList::NotLoaded,
            backlog: None,
            space_input: String::new(),
            key_input: String::new(),
            space_focus: cx.focus_handle(),
            key_focus: cx.focus_handle(),
            backlog_note: None,
        };
        // 起動したら、裏でそれぞれにアクセスできるかを確かめる
        view.check_claude(cx);
        view.check_github(cx);
        view.check_backlog(cx);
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
        let backlog = self.backlog.as_ref().map(BacklogStatus::is_ok);
        format!(
            "project-bridge\nClaude {}  GitHub {}  Backlog {}",
            mark(claude),
            mark(github),
            mark(backlog)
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
                |v, cx| v.load_repos(cx),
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
            .rounded_md()
            .bg(rgb(COLOR_INPUT));
        for (i, repo) in repos.iter().enumerate() {
            list = list.child(repo_row(i, repo, cx));
        }
        container = container.child(list);
        container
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

    fn check_backlog(&mut self, cx: &mut Context<Self>) {
        self.backlog = None;
        Self::run_in_background(cx, backlog::check, |view, status, _| {
            if let BacklogStatus::InvalidKey { space } = &status {
                view.space_input = space.clone();
            }
            view.backlog = Some(status);
        });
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
        self.backlog = None;
        let credentials = backlog::Credentials { space, api_key };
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
            |view, (status, saved), _| {
                if status.is_ok() {
                    view.key_input.clear();
                }
                if let Err(e) = saved {
                    view.backlog_note = Some(e);
                }
                view.backlog = Some(status);
            },
        );
        cx.notify();
    }

    /// 保存した Backlog の接続情報を消す
    fn disconnect_backlog(&mut self, cx: &mut Context<Self>) {
        self.backlog_note = backlog::delete().err();
        self.backlog = Some(BacklogStatus::NotConfigured);
        cx.notify();
    }

    /// 入力欄でのキー入力（文字・Backspace・Ctrl+V）
    fn on_input_key(field: Field, event: &KeyDownEvent, view: &mut Self, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let text = match field {
            Field::Space => &mut view.space_input,
            Field::ApiKey => &mut view.key_input,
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
            Field::ApiKey => ("●".repeat(self.key_input.chars().count()), &self.key_focus),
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

/// Backlog の入力欄の種類
#[derive(Clone, Copy)]
enum Field {
    Space,
    ApiKey,
}

impl Field {
    fn id(self) -> &'static str {
        match self {
            Self::Space => "backlog-space",
            Self::ApiKey => "backlog-api-key",
        }
    }
}

/// ボタン
fn button(
    id: &'static str,
    label: &'static str,
    cx: &mut Context<MainView>,
    on_click: impl Fn(&mut MainView, &mut Context<MainView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(COLOR_BUTTON))
        .hover(|s| s.bg(rgb(COLOR_BUTTON_HOVER)))
        .cursor_pointer()
        .text_color(rgb(COLOR_TEXT))
        .child(label)
        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| on_click(view, cx)))
}

/// 小さな札（公開・非公開、権限など）
fn badge(text: &'static str, color: u32) -> Div {
    div()
        .flex_shrink_0()
        .px_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(color))
        .text_xs()
        .text_color(rgb(color))
        .child(text)
}

/// リポジトリ一覧の 1 行。クリックすると標準ブラウザで開く
fn repo_row(index: usize, repo: &Repo, cx: &mut Context<MainView>) -> Stateful<Div> {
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
        let backlog = match &self.backlog {
            None => section("Backlog", ("確認しています…".into(), None)),
            Some(status @ BacklogStatus::Connected { .. }) => {
                section("Backlog", (status.message(), Some(true))).child(
                    div()
                        .flex()
                        .gap_2()
                        .child(button("backlog-recheck", "再確認", cx, |v, cx| {
                            v.check_backlog(cx)
                        }))
                        .child(button(
                            "backlog-disconnect",
                            "接続を解除",
                            cx,
                            |v, cx| v.disconnect_backlog(cx),
                        )),
                )
            }
            Some(status) => {
                let mut s = section("Backlog", (status.message(), Some(false)))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(div().w(px(90.)).child("スペース"))
                            .child(self.input(Field::Space, "example.backlog.jp", window, cx))
                            .child(button(
                                "backlog-open-api",
                                "API キーを発行",
                                cx,
                                |v, cx| v.open_backlog_api_page(cx),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(div().w(px(90.)).child("API キー"))
                            .child(self.input(
                                Field::ApiKey,
                                "クリックして Ctrl+V で貼り付け",
                                window,
                                cx,
                            ))
                            .child(button("backlog-save", "保存して確認", cx, |v, cx| {
                                v.save_backlog(cx)
                            })),
                    );
                if let Some(note) = &self.backlog_note {
                    s = s.child(
                        div()
                            .text_color(rgb(COLOR_NG))
                            .child(SharedString::from(note.clone())),
                    );
                }
                s
            }
        };

        // 中身がウィンドウより長くなったら、全体をスクロールできるようにする
        div()
            .id("root")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .size_full()
            .p_6()
            .bg(rgb(COLOR_BG))
            .text_color(rgb(COLOR_TEXT))
            .child(claude)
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
