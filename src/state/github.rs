//! GitHub のログインと、GitHub から読んだもの（リポジトリの一覧・ルール・Issue の数）。

use std::collections::HashMap;

use gpui::{Context, EventEmitter};

use super::run_in_background;
use crate::cases::Case;
use crate::github::auth::{self, GithubStatus, Repo};
use crate::github::issues::{self, IssueFacts};
use crate::github::rules::{self, RepoRules};

/// ログインの状態
pub enum Login {
    Checking,
    /// ブラウザでのログインを待っている
    Waiting {
        code: Option<String>,
    },
    Done(GithubStatus),
}

/// アクセスできるリポジトリの一覧の状態
pub enum RepoList {
    /// まだ取っていない（ログインしていないなど）
    NotLoaded,
    Loading,
    Loaded(Vec<Repo>),
    Failed(String),
}

/// GitHub から読んだもの（None なら確認中）
pub type Fact<T> = Option<Result<T, String>>;

/// GitHub にアクセスできると確かめられた
pub struct GithubReady;

pub struct GithubState {
    login: Login,
    /// 案件に入れる候補
    repos: RepoList,
    /// ブランチと PR のルール（リポジトリの ID ごと）
    rules: HashMap<u64, Fact<RepoRules>>,
    /// タスク管理に使う Issue の事実（リポジトリの ID ごと）
    issues: HashMap<u64, Fact<IssueFacts>>,
}

impl EventEmitter<GithubReady> for GithubState {}

impl GithubState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut state = Self {
            login: Login::Checking,
            repos: RepoList::NotLoaded,
            rules: HashMap::new(),
            issues: HashMap::new(),
        };
        state.check(cx);
        state
    }

    pub fn login_state(&self) -> &Login {
        &self.login
    }

    pub fn repos(&self) -> &RepoList {
        &self.repos
    }

    pub fn rules_of(&self, repo_id: u64) -> Option<&Fact<RepoRules>> {
        self.rules.get(&repo_id)
    }

    pub fn issues_of(&self, repo_id: u64) -> Option<&Fact<IssueFacts>> {
        self.issues.get(&repo_id)
    }

    pub fn is_ok(&self) -> Option<bool> {
        match &self.login {
            Login::Done(status) => Some(status.is_ok()),
            _ => None,
        }
    }

    pub fn check(&mut self, cx: &mut Context<Self>) {
        self.login = Login::Checking;
        run_in_background(cx, auth::check, |state, status, cx| {
            let logged_in = status.is_ok();
            state.login = Login::Done(status);
            // アクセスできると分かったら、リポジトリの一覧も取る
            if logged_in {
                state.load_repos(cx);
                cx.emit(GithubReady);
            } else {
                state.repos = RepoList::NotLoaded;
            }
        });
        cx.notify();
    }

    /// gh でブラウザログインする
    pub fn log_in(&mut self, cx: &mut Context<Self>) {
        self.login = Login::Waiting { code: None };
        run_in_background(cx, auth::start_login, |state, result, cx| {
            let session = match result {
                Ok(session) => session,
                Err(e) => {
                    state.login = Login::Done(GithubStatus::Error(e));
                    return;
                }
            };
            state.login = Login::Waiting {
                code: Some(session.code.clone()),
            };
            // WebView は使わず、標準ブラウザで開く
            cx.open_url(&session.url);
            run_in_background(
                cx,
                move || session.wait(),
                |state, result, cx| match result {
                    Ok(()) => state.check(cx),
                    Err(e) => state.login = Login::Done(GithubStatus::Error(e)),
                },
            );
        });
        cx.notify();
    }

    /// アクセスできるリポジトリの一覧を取る
    pub fn load_repos(&mut self, cx: &mut Context<Self>) {
        self.repos = RepoList::Loading;
        run_in_background(cx, auth::list_repos, |state, result, _| {
            state.repos = match result {
                Ok(repos) => RepoList::Loaded(repos),
                Err(e) => RepoList::Failed(e),
            };
        });
        cx.notify();
    }

    /// 案件について GitHub から読むもののうち、まだ読んでいないものを読む
    pub fn load_facts(&mut self, case: &Case, cx: &mut Context<Self>) {
        if self.is_ok() != Some(true) {
            return;
        }
        for repo in &case.repos {
            if self.rules.contains_key(&repo.id) {
                continue;
            }
            self.rules.insert(repo.id, None);
            let (id, name) = (repo.id, repo.full_name.clone());
            let target = case.workflow(id).target;
            run_in_background(
                cx,
                move || rules::read(&name, target.as_deref()),
                move |state, result, _| {
                    state.rules.insert(id, Some(result));
                },
            );
        }
        for repo in case.issue_repos() {
            if self.issues.contains_key(&repo.id) {
                continue;
            }
            self.issues.insert(repo.id, None);
            let (id, name) = (repo.id, repo.full_name.clone());
            run_in_background(
                cx,
                move || issues::facts(&name),
                move |state, result, _| {
                    state.issues.insert(id, Some(result));
                },
            );
        }
        cx.notify();
    }

    /// 案件について読んだものを読み直す
    pub fn reload_facts(&mut self, case: &Case, cx: &mut Context<Self>) {
        if self.is_ok() != Some(true) {
            return;
        }
        let in_case = |id: &u64| case.repos.iter().any(|r| r.id == *id);
        // 読んでいる途中のものは、そのまま待つ
        self.rules
            .retain(|id, rules| rules.is_none() || !in_case(id));
        self.issues
            .retain(|id, facts| facts.is_none() || !in_case(id));
        self.load_facts(case, cx);
    }
}
