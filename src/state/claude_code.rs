//! Claude Code との連携（MCP）。接続の待ち受けと、この PC の Claude Code ごとの、使えるかの確認。

use async_channel::Sender;
use gpui::{ClipboardItem, Context};

use super::run_in_background;
use crate::claude::clients::{self, ClientStatus, Place};
use crate::launch::Editor;
use crate::{gateway, log};

pub struct ClaudeCodeState {
    /// 接続の待ち受け（Err は始められなかった理由）
    listening: Result<(), String>,
    /// 登録コマンドをコピーしたときの知らせ
    note: Option<Result<String, String>>,
    /// 使えるかの確認（None なら確認中）
    clients: Vec<(Place, Option<ClientStatus>)>,
}

impl ClaudeCodeState {
    pub fn new(proposals: Sender<Editor>, cx: &mut Context<Self>) -> Self {
        let mut state = Self {
            listening: gateway::start(proposals).inspect_err(|e| log::error(e)),
            note: None,
            clients: Vec::new(),
        };
        state.check_all(cx);
        state
    }

    pub fn listening(&self) -> &Result<(), String> {
        &self.listening
    }

    pub fn note(&self) -> Option<&Result<String, String>> {
        self.note.as_ref()
    }

    pub fn clients(&self) -> &[(Place, Option<ClientStatus>)] {
        &self.clients
    }

    /// その場所の Claude Code から使えるか（None なら確認中）
    pub fn status_of(&self, place: &Place) -> Option<&ClientStatus> {
        let (_, status) = self.clients.iter().find(|(p, _)| p == place)?;
        status.as_ref()
    }

    /// まとめて確かめる（止まっている WSL は起動しない）
    pub fn check_all(&mut self, cx: &mut Context<Self>) {
        run_in_background(cx, clients::places, |state, places, cx| {
            let mut old = std::mem::take(&mut state.clients);
            for place in places {
                let index = old.iter().position(|(p, _)| *p == place);
                let status = index.and_then(|i| old.swap_remove(i).1);
                state.clients.push((place.clone(), status));
                state.check(place, false, cx);
            }
        });
    }

    /// 利用者の操作で確かめ直す（止まっている WSL は起動する）
    pub fn recheck(&mut self, place: Place, cx: &mut Context<Self>) {
        if let Some((_, status)) = self.clients.iter_mut().find(|(p, _)| *p == place) {
            *status = None;
        }
        self.check(place, true, cx);
        cx.notify();
    }

    fn check(&mut self, place: Place, start_wsl: bool, cx: &mut Context<Self>) {
        let target = place.clone();
        run_in_background(
            cx,
            move || clients::check(&target, start_wsl),
            move |state, status, _| {
                let Some((_, current)) = state.clients.iter_mut().find(|(p, _)| *p == place) else {
                    return;
                };
                // WSL は使わないとすぐ止まるので、前に確かめた結果があれば残す
                if status != ClientStatus::WslStopped || current.is_none() {
                    *current = Some(status);
                }
            },
        );
    }

    /// Claude Code に登録するコマンドをクリップボードに入れる
    pub fn copy_register_command(&mut self, wsl: bool, cx: &mut Context<Self>) {
        self.note = Some(gateway::register_command(wsl).map(|command| {
            cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
            let shell = if wsl { "WSL" } else { "PowerShell" };
            format!("コピーしました。{shell} に貼り付けて実行してください: {command}")
        }));
        cx.notify();
    }
}
