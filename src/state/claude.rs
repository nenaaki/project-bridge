//! Claude のサブスクを使えるか。

use gpui::Context;

use super::run_in_background;
use crate::claude::auth::{self, AuthStatus};

pub struct ClaudeState {
    /// 確認結果（None は確認中）
    status: Option<AuthStatus>,
}

impl ClaudeState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut state = Self { status: None };
        state.check(cx);
        state
    }

    pub fn status(&self) -> Option<&AuthStatus> {
        self.status.as_ref()
    }

    pub fn is_ok(&self) -> Option<bool> {
        self.status.as_ref().map(AuthStatus::is_ok)
    }

    pub fn check(&mut self, cx: &mut Context<Self>) {
        self.status = None;
        run_in_background(cx, auth::check, |state, status, _| {
            state.status = Some(status);
        });
        cx.notify();
    }
}
