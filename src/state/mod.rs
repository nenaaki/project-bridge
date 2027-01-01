//! 画面から切り離した、アプリの状態。
//!
//! 接続と案件ごとに 1 つの型があり、それぞれが自分の確認・保存を受け持つ（GPUI の `Entity`）。
//! 画面（`ui`）はここを読み、操作を頼む。ここから画面は触らない。

mod backlog;
mod claude;
mod claude_code;
mod github;
mod knowledge;
mod launch;
mod schedules;
mod settings_requests;
mod workspace;

use gpui::{App, Context, Entity, prelude::*};

pub use backlog::{Adding, BacklogEvent, BacklogSpace, BacklogState, ProjectList};
pub use claude::ClaudeState;
pub use claude_code::ClaudeCodeState;
pub use github::{Fact, GithubState, Login, RepoList};
pub use knowledge::KnowledgeState;
pub use launch::{EditorProposed, LaunchState};
pub use schedules::ScheduleState;
pub use settings_requests::{SettingsProposed, SettingsRequests};
pub use workspace::{LocalInfo, ShareAdded, Workspace};

use crate::gateway::Requests;
use github::GithubReady;
use launch::Launched;
use workspace::CaseChanged;

/// アプリの状態の一式。中身は共有しているので、画面ごとに複製して持つ
#[derive(Clone)]
pub struct AppState {
    pub claude: Entity<ClaudeState>,
    pub claude_code: Entity<ClaudeCodeState>,
    pub github: Entity<GithubState>,
    pub backlog: Entity<BacklogState>,
    pub launch: Entity<LaunchState>,
    pub schedules: Entity<ScheduleState>,
    pub settings: Entity<SettingsRequests>,
    pub workspace: Entity<Workspace>,
}

impl AppState {
    /// 設定を読み、裏でそれぞれにアクセスできるかを確かめ始める
    pub fn new(cx: &mut App) -> Self {
        // Claude Code から頼まれたものを、待ち受けのスレッドから画面に渡す
        let (editors, asked_editors) = async_channel::unbounded();
        let (settings, asked_settings) = async_channel::unbounded();
        let requests = Requests { editors, settings };
        let workspace = cx.new(Workspace::new);
        let state = Self {
            claude: cx.new(ClaudeState::new),
            claude_code: cx.new(|cx| ClaudeCodeState::new(requests, cx)),
            github: cx.new(GithubState::new),
            backlog: cx.new(BacklogState::new),
            launch: cx.new(|cx| LaunchState::new(asked_editors, cx)),
            schedules: cx.new(|cx| ScheduleState::new(workspace.clone(), cx)),
            settings: cx.new(|cx| SettingsRequests::new(workspace.clone(), asked_settings, cx)),
            workspace,
        };
        // いまの案件が変わったときと、GitHub を使えるとわかったときに、案件に要るものを読む
        let github = state.github.clone();
        cx.subscribe(&state.workspace, move |workspace, _: &CaseChanged, cx| {
            load_case_facts(&github, &workspace, cx)
        })
        .detach();
        let workspace = state.workspace.clone();
        cx.subscribe(&state.github, move |github, _: &GithubReady, cx| {
            load_case_facts(&github, &workspace, cx)
        })
        .detach();
        // 起動できなかった理由は、押したボタンのある案件の画面に出す
        let workspace = state.workspace.clone();
        cx.subscribe(&state.launch, move |_, launched: &Launched, cx| {
            let note = launched.0.clone();
            workspace.update(cx, |workspace, cx| workspace.set_note(note, cx));
        })
        .detach();
        state
    }

    /// サービスごとに使えるか（None は確認中）
    pub fn service_states(&self, cx: &App) -> [(&'static str, Option<bool>); 3] {
        [
            ("Claude", self.claude.read(cx).is_ok()),
            ("GitHub", self.github.read(cx).is_ok()),
            ("Backlog", self.backlog.read(cx).is_ok()),
        ]
    }

    /// いまの案件について、わかっていることを確かめ直す（止まっている WSL は起動する）
    pub fn recheck_case(&self, cx: &mut App) {
        let Some(case) = self.workspace.read(cx).current_case().cloned() else {
            return;
        };
        self.github
            .update(cx, |github, cx| github.reload_facts(&case, cx));
        let places = self
            .workspace
            .update(cx, |workspace, cx| workspace.recheck_case(&case, cx));
        self.claude_code.update(cx, |claude_code, cx| {
            for place in places {
                claude_code.recheck(place, cx);
            }
        });
    }
}

fn load_case_facts(github: &Entity<GithubState>, workspace: &Entity<Workspace>, cx: &mut App) {
    if let Some(case) = workspace.read(cx).current_case().cloned() {
        github.update(cx, |github, cx| github.load_facts(&case, cx));
    }
}

/// `work` を裏のスレッドで動かし、終わったら `apply` で状態に反映する
fn run_in_background<T: 'static, R: Send + 'static>(
    cx: &mut Context<T>,
    work: impl FnOnce() -> R + Send + 'static,
    apply: impl FnOnce(&mut T, R, &mut Context<T>) + 'static,
) {
    cx.spawn(async move |this, cx| {
        let result = cx.background_executor().spawn(async move { work() }).await;
        this.update(cx, |state, cx| {
            apply(state, result, cx);
            cx.notify();
        })
        .ok();
    })
    .detach();
}
