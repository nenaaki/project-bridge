//! Backlog のスペースの登録と、参加しているプロジェクトの一覧。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Context, EventEmitter};

use super::run_in_background;
use crate::backlog::oauth::{self, OAuthApp};
use crate::backlog::spaces::{self, Credentials};
use crate::backlog::{self, BacklogStatus, Project};

/// 登録したスペース 1 つ
pub struct BacklogSpace {
    pub space: String,
    /// 確認結果（None は確認中）
    pub status: Option<BacklogStatus>,
}

impl BacklogSpace {
    pub fn is_ok(&self) -> bool {
        self.status.as_ref().is_some_and(BacklogStatus::is_ok)
    }
}

/// スペースの追加の状態
pub enum Adding {
    Idle,
    /// API キーを確かめている
    CheckingKey,
    /// ブラウザでの許可を待っている（中の値を true にするとやめる）
    WaitingBrowser(Arc<AtomicBool>),
}

/// 案件に入れる候補にするプロジェクトの状態
pub enum ProjectList {
    NotLoaded,
    Loading,
    /// スペースごとのプロジェクト一覧（スペースごとに失敗することがある）
    Loaded(Vec<(String, Result<Vec<Project>, String>)>),
}

/// スペースを登録できた（入力したものは、もう要らない）
pub enum BacklogEvent {
    /// API キーで
    KeyAdded,
    /// OAuth のログインで
    LoginAdded,
}

pub struct BacklogState {
    /// 登録したスペース（None は一覧を読み込み中、Err は読み込めなかった）
    spaces: Option<Result<Vec<BacklogSpace>, String>>,
    adding: Adding,
    /// OAuth の client_id と client_secret を保存してあるか
    app_saved: bool,
    /// 注意（入力の誤りなど）
    note: Option<String>,
    projects: ProjectList,
    /// スペースの一覧を読み終えたら、プロジェクトの一覧を取る
    projects_wanted: bool,
}

impl EventEmitter<BacklogEvent> for BacklogState {}

impl BacklogState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut state = Self {
            spaces: None,
            adding: Adding::Idle,
            app_saved: false,
            note: None,
            projects: ProjectList::NotLoaded,
            projects_wanted: false,
        };
        state.load(cx);
        state
    }

    pub fn spaces(&self) -> Option<&Result<Vec<BacklogSpace>, String>> {
        self.spaces.as_ref()
    }

    pub fn adding(&self) -> &Adding {
        &self.adding
    }

    pub fn app_saved(&self) -> bool {
        self.app_saved
    }

    pub fn note(&self) -> Option<&String> {
        self.note.as_ref()
    }

    pub fn projects(&self) -> &ProjectList {
        &self.projects
    }

    /// 登録したスペースが全部使えれば、使えるとする
    pub fn is_ok(&self) -> Option<bool> {
        match &self.spaces {
            Some(Ok(spaces)) if spaces.iter().all(|s| s.status.is_some()) => {
                Some(!spaces.is_empty() && spaces.iter().all(BacklogSpace::is_ok))
            }
            Some(Err(_)) => Some(false),
            _ => None,
        }
    }

    /// 登録したスペースの一覧を読み、それぞれを確かめる
    fn load(&mut self, cx: &mut Context<Self>) {
        run_in_background(cx, spaces::list, |state, result, cx| {
            match result {
                Ok(spaces) => {
                    state.spaces = Some(Ok(spaces
                        .iter()
                        .map(|space| BacklogSpace {
                            space: space.clone(),
                            status: None,
                        })
                        .collect()));
                    for space in spaces {
                        state.check_space(space, cx);
                    }
                }
                Err(e) => state.spaces = Some(Err(e)),
            }
            if std::mem::take(&mut state.projects_wanted) {
                state.load_projects(cx);
            }
        });
        run_in_background(
            cx,
            backlog::load_oauth_app,
            |state, result, _| match result {
                Ok(app) => state.app_saved = app.is_some(),
                Err(e) => state.note = Some(e),
            },
        );
    }

    fn space_mut(&mut self, space: &str) -> Option<&mut BacklogSpace> {
        match &mut self.spaces {
            Some(Ok(spaces)) => spaces.iter_mut().find(|s| s.space == space),
            _ => None,
        }
    }

    /// 登録した 1 つのスペースを確かめ直す
    pub fn check_space(&mut self, space: String, cx: &mut Context<Self>) {
        if let Some(entry) = self.space_mut(&space) {
            entry.status = None;
        }
        run_in_background(
            cx,
            {
                let space = space.clone();
                move || backlog::check(&space)
            },
            move |state, status, _| {
                if let Some(entry) = state.space_mut(&space) {
                    entry.status = Some(status);
                }
            },
        );
        cx.notify();
    }

    /// スペースの登録を消す
    pub fn delete_space(&mut self, space: String, cx: &mut Context<Self>) {
        if let Some(Ok(spaces)) = &mut self.spaces {
            spaces.retain(|s| s.space != space);
        }
        run_in_background(
            cx,
            move || spaces::delete(&space),
            |state, result, _| state.note = result.err(),
        );
        cx.notify();
    }

    /// 新しい API キーを入れてもらう
    pub fn ask_new_key(&mut self, space: &str, cx: &mut Context<Self>) {
        self.set_note(
            format!("{space} の新しい API キーを貼って「登録して確認」を押してください"),
            cx,
        );
    }

    fn set_note(&mut self, note: String, cx: &mut Context<Self>) {
        self.note = Some(note);
        cx.notify();
    }

    /// 入力された client_id と client_secret。両方とも空なら、保存してあるものを使う（None）
    fn entered_app(
        &self,
        client_id: &str,
        client_secret: &str,
    ) -> Result<Option<OAuthApp>, String> {
        let client_id = client_id.trim().to_string();
        let client_secret = client_secret.trim().to_string();
        match (client_id.is_empty(), client_secret.is_empty()) {
            (false, false) => Ok(Some(OAuthApp {
                client_id,
                client_secret,
            })),
            (true, true) if self.app_saved => Ok(None),
            _ => Err("client_id と client_secret を両方入れてください".into()),
        }
    }

    /// 標準ブラウザで Backlog の許可のページを開き、OAuth で接続する
    pub fn connect(
        &mut self,
        space: &str,
        client_id: &str,
        client_secret: &str,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.adding, Adding::Idle) {
            return;
        }
        let input = spaces::normalize(space).and_then(|space| {
            self.entered_app(client_id, client_secret)
                .map(|app| (space, app))
        });
        let (space, app) = match input {
            Ok(input) => input,
            Err(e) => return self.set_note(e, cx),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.note = None;
        self.adding = Adding::WaitingBrowser(cancel.clone());
        run_in_background(
            cx,
            move || {
                let app = match app {
                    Some(app) => app,
                    None => backlog::load_oauth_app()?
                        .ok_or("client_id と client_secret を入れてください")?,
                };
                oauth::start(&space, app, cancel)
            },
            |state, result, cx| {
                let session = match result {
                    Ok(session) => session,
                    Err(e) => {
                        state.adding = Adding::Idle;
                        state.note = Some(e);
                        return;
                    }
                };
                // WebView は使わず、標準ブラウザで開く
                cx.open_url(&session.url);
                let space = session.space.clone();
                run_in_background(
                    cx,
                    move || backlog::finish_oauth(&session),
                    move |state, result, cx| {
                        state.adding = Adding::Idle;
                        match result {
                            Ok(status) if status.is_ok() => {
                                state.app_saved = true;
                                state.added(space, status);
                                cx.emit(BacklogEvent::LoginAdded);
                            }
                            Ok(status) => {
                                state.note = Some(format!("{space}: {}", status.message()))
                            }
                            Err(e) => state.note = Some(e),
                        }
                    },
                );
            },
        );
        cx.notify();
    }

    /// ブラウザでの許可を待つのをやめる
    pub fn cancel_login(&self) {
        if let Adding::WaitingBrowser(cancel) = &self.adding {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// 接続できたスペースを一覧に足す（同じスペースがあれば結果を置き換える）
    fn added(&mut self, space: String, status: BacklogStatus) {
        if let Some(entry) = self.space_mut(&space) {
            entry.status = Some(status);
        } else if let Some(Ok(spaces)) = &mut self.spaces {
            spaces.push(BacklogSpace {
                space,
                status: Some(status),
            });
        }
    }

    /// 入力されたスペースの API キー発行ページを標準ブラウザで開く
    pub fn open_api_page(&mut self, space: &str, cx: &mut Context<Self>) {
        match spaces::normalize(space) {
            Ok(space) => {
                self.note = None;
                cx.open_url(&spaces::api_settings_url(&space));
                cx.notify();
            }
            Err(e) => self.set_note(e, cx),
        }
    }

    /// 入力された API キーを確かめ、使えれば保存する
    pub fn add_key(&mut self, space: &str, api_key: &str, cx: &mut Context<Self>) {
        if !matches!(self.adding, Adding::Idle) {
            return;
        }
        let space = match spaces::normalize(space) {
            Ok(space) => space,
            Err(e) => return self.set_note(e, cx),
        };
        let api_key = api_key.trim().to_string();
        if api_key.is_empty() {
            return self.set_note("API キーを入れてください".into(), cx);
        }
        self.note = None;
        self.adding = Adding::CheckingKey;
        let credentials = Credentials {
            space: space.clone(),
            api_key,
        };
        run_in_background(
            cx,
            move || {
                let status = backlog::verify(&credentials);
                // 使えると分かったものだけ保存する
                let saved = if status.is_ok() {
                    spaces::save(&credentials)
                } else {
                    Ok(())
                };
                (status, saved)
            },
            move |state, (status, saved), cx| {
                state.adding = Adding::Idle;
                match saved {
                    Err(e) => state.note = Some(e),
                    Ok(()) if status.is_ok() => {
                        state.added(space, status);
                        cx.emit(BacklogEvent::KeyAdded);
                    }
                    // 使えないキーは登録しない
                    Ok(()) => state.note = Some(format!("{space}: {}", status.message())),
                }
            },
        );
        cx.notify();
    }

    /// スペースごとに、プロジェクトの一覧を取る
    pub fn load_projects(&mut self, cx: &mut Context<Self>) {
        let spaces: Vec<String> = match &self.spaces {
            None => {
                self.projects_wanted = true;
                return;
            }
            Some(Ok(spaces)) => spaces.iter().map(|s| s.space.clone()).collect(),
            Some(Err(e)) => {
                self.projects = ProjectList::Loaded(vec![("Backlog".into(), Err(e.clone()))]);
                cx.notify();
                return;
            }
        };
        self.projects = ProjectList::Loading;
        run_in_background(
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
            |state, result, _| state.projects = ProjectList::Loaded(result),
        );
        cx.notify();
    }
}
