//! Claude Code 連携（MCP）の欄。

use gpui::{Context, Div, Entity, SharedString, Window, div, prelude::*, px, rgb};

use super::section;
use crate::claude::clients::{ClientStatus, Place};
use crate::state::ClaudeCodeState;
use crate::ui::theme;
use crate::ui::widgets::{self, ask, button, link};

pub struct ClaudeCodeSection {
    state: Entity<ClaudeCodeState>,
}

impl ClaudeCodeSection {
    pub fn new(state: Entity<ClaudeCodeState>) -> Self {
        Self { state }
    }

    /// Windows か WSL の Claude Code 1 つから使えるか
    fn client_row(&self, index: usize, place: &Place, status: Option<&ClientStatus>) -> Div {
        let (text, color) = match status {
            None => ("確認しています…".to_string(), theme::MUTED),
            Some(status) => (status.message(), theme::of_state(status.is_ok())),
        };
        let recheck = status.is_some().then(|| {
            let place = place.clone();
            link(
                ("client-check", index),
                "確かめる",
                ask(&self.state, move |state, cx| {
                    state.recheck(place.clone(), cx)
                }),
            )
        });
        div()
            .flex()
            .gap_3()
            .child(
                div()
                    .w(px(150.))
                    .flex_shrink_0()
                    .truncate()
                    .child(SharedString::from(place.label())),
            )
            .child(widgets::text(text, color).flex_1().min_w_0())
            .children(recheck)
    }
}

impl Render for ClaudeCodeSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let section = match state.listening() {
            Ok(()) => section(
                "Claude Code 連携（MCP）",
                "Claude Code からの接続を待っています（ポートは使いません）",
                Some(true),
            ),
            Err(e) => section("Claude Code 連携（MCP）", e.clone(), Some(false)),
        };
        let clients = state.clients().iter().enumerate();
        let note = state.note().map(|note| {
            let (text, color) = match note {
                Ok(text) => (text, theme::MUTED),
                Err(text) => (text, theme::NG),
            };
            widgets::text(text.clone(), color).text_xs()
        });
        section
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button(
                        "gateway-copy",
                        "登録コマンドをコピー（Windows）",
                        ask(&self.state, |state, cx| {
                            state.copy_register_command(false, cx)
                        }),
                    ))
                    .child(button(
                        "gateway-copy-wsl",
                        "登録コマンドをコピー（WSL）",
                        ask(&self.state, |state, cx| {
                            state.copy_register_command(true, cx)
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_sm()
                    .text_color(rgb(theme::TEXT))
                    .children(
                        clients
                            .map(|(i, (place, status))| self.client_row(i, place, status.as_ref())),
                    ),
            )
            .children(note)
    }
}
