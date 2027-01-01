//! 接続の設定の画面（サービスへのログインと、Claude Code への登録）。

mod backlog;
mod claude_code;
mod editor_form;
mod launch;
mod plain_input;

use gpui::{Context, Div, Entity, SharedString, Window, div, prelude::*, rgb};

use super::theme;
use super::widgets::{ask, button};
use crate::state::{AppState, Login};
use backlog::BacklogSection;
use claude_code::ClaudeCodeSection;
use launch::LaunchSection;

pub struct SettingsView {
    state: AppState,
    claude_code: Entity<ClaudeCodeSection>,
    backlog: Entity<BacklogSection>,
    launch: Entity<LaunchSection>,
}

impl SettingsView {
    pub fn new(state: AppState, cx: &mut Context<Self>) -> Self {
        Self {
            claude_code: cx.new(|_| ClaudeCodeSection::new(state.claude_code.clone())),
            backlog: cx.new(|cx| BacklogSection::new(state.backlog.clone(), cx)),
            launch: cx.new(|cx| LaunchSection::new(state.launch.clone(), cx)),
            state,
        }
    }

    fn claude_section(&self, cx: &Context<Self>) -> Div {
        let Some(status) = self.state.claude.read(cx).status() else {
            return section("Claude", "確認しています…", None);
        };
        section("Claude", status.message(), Some(status.is_ok())).child(div().flex().child(button(
            "claude-recheck",
            "再確認",
            ask(&self.state.claude, |claude, cx| claude.check(cx)),
        )))
    }

    fn github_section(&self, cx: &Context<Self>) -> Div {
        let status = match self.state.github.read(cx).login_state() {
            Login::Checking => return section("GitHub", "確認しています…", None),
            Login::Waiting { code: None } => {
                return section("GitHub", "ログインを始めています…", None);
            }
            Login::Waiting { code: Some(code) } => {
                let text = format!(
                    "ブラウザで開いたページにコード {code} を入力してください（クリップボードにコピー済み）"
                );
                return section("GitHub", text, None);
            }
            Login::Done(status) => status,
        };
        let log_in = status.can_login().then(|| {
            button(
                "github-login",
                "ブラウザでログイン",
                ask(&self.state.github, |github, cx| github.log_in(cx)),
            )
        });
        section("GitHub", status.message(), Some(status.is_ok())).child(
            div().flex().gap_2().children(log_in).child(button(
                "github-recheck",
                "再確認",
                ask(&self.state.github, |github, cx| github.check(cx)),
            )),
        )
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.claude_section(cx))
            .child(self.claude_code.clone())
            .child(self.github_section(cx))
            .child(self.backlog.clone())
            .child(self.launch.clone())
    }
}

/// 1 つのサービスの欄。`ok` は使えるか（None は確認中）
fn section(title: &'static str, status: impl Into<SharedString>, ok: Option<bool>) -> Div {
    let color = match ok {
        None => theme::TEXT,
        ok => theme::of_state(ok),
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded_lg()
        .bg(rgb(theme::PANEL))
        .child(div().text_lg().text_color(rgb(theme::MUTED)).child(title))
        .child(div().text_color(rgb(color)).child(status.into()))
}
