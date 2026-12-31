//! Backlog の欄。登録したスペースの一覧と、スペースを追加する欄。

use gpui::{Context, Div, Entity, SharedString, Window, div, prelude::*, px, rgb};

use super::plain_input::PlainInput;
use super::section;
use crate::backlog::{BacklogStatus, oauth};
use crate::state::{Adding, BacklogEvent, BacklogSpace, BacklogState};
use crate::ui::theme;
use crate::ui::widgets::{self, ask, button};

const PASTE_HINT: &str = "クリックして Ctrl+V で貼り付け";
const SAVED_HINT: &str = "保存済み（変えるときだけ入れる）";

pub struct BacklogSection {
    state: Entity<BacklogState>,
    space: Entity<PlainInput>,
    api_key: Entity<PlainInput>,
    client_id: Entity<PlainInput>,
    client_secret: Entity<PlainInput>,
}

impl BacklogSection {
    pub fn new(state: Entity<BacklogState>, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&state, |section, _, event, cx| section.added(event, cx))
            .detach();
        cx.observe(&state, |section, _, cx| section.show_hints(cx))
            .detach();
        Self {
            state,
            space: cx.new(|cx| PlainInput::new("backlog-space", "example.backlog.jp", cx)),
            api_key: cx.new(|cx| PlainInput::new("backlog-api-key", PASTE_HINT, cx).secret()),
            client_id: cx.new(|cx| PlainInput::new("backlog-client-id", PASTE_HINT, cx)),
            client_secret: cx
                .new(|cx| PlainInput::new("backlog-client-secret", PASTE_HINT, cx).secret()),
        }
    }

    /// 登録できたので、入力したものを消す
    fn added(&mut self, event: &BacklogEvent, cx: &mut Context<Self>) {
        let mut used = vec![&self.space, &self.api_key];
        if matches!(event, BacklogEvent::LoginAdded) {
            used.extend([&self.client_id, &self.client_secret]);
        }
        for input in used {
            input.update(cx, |input, cx| input.set_value(String::new(), cx));
        }
    }

    /// client_id と client_secret を保存してあるかを、入力欄に出す
    fn show_hints(&mut self, cx: &mut Context<Self>) {
        let hint = if self.state.read(cx).app_saved() {
            SAVED_HINT
        } else {
            PASTE_HINT
        };
        for input in [&self.client_id, &self.client_secret] {
            input.update(cx, |input, cx| input.set_placeholder(hint, cx));
        }
        cx.notify();
    }

    fn connect(&mut self, space: &str, cx: &mut Context<Self>) {
        let client_id = self.client_id.read(cx).value().to_string();
        let client_secret = self.client_secret.read(cx).value().to_string();
        self.state.update(cx, |state, cx| {
            state.connect(space, &client_id, &client_secret, cx)
        });
    }

    fn connect_entered(&mut self, cx: &mut Context<Self>) {
        let space = self.space.read(cx).value().to_string();
        self.connect(&space, cx);
    }

    fn add_key(&mut self, cx: &mut Context<Self>) {
        let space = self.space.read(cx).value().to_string();
        let api_key = self.api_key.read(cx).value().to_string();
        self.state
            .update(cx, |state, cx| state.add_key(&space, &api_key, cx));
    }

    fn open_api_page(&mut self, cx: &mut Context<Self>) {
        let space = self.space.read(cx).value().to_string();
        self.state
            .update(cx, |state, cx| state.open_api_page(&space, cx));
    }

    /// 登録したスペースの API キーを入れ直す（追加の欄にスペースを入れる）
    fn edit_key(&mut self, space: &str, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.ask_new_key(space, cx));
        self.space
            .update(cx, |input, cx| input.set_value(space.to_string(), cx));
        self.api_key
            .update(cx, |input, cx| input.set_value(String::new(), cx));
    }

    /// 登録したスペースの 1 行
    fn space_row(&self, index: usize, entry: &BacklogSpace, cx: &Context<Self>) -> Div {
        let (text, color) = match &entry.status {
            None => ("確認しています…".to_string(), theme::MUTED),
            Some(status) => (status.message(), theme::of_state(Some(status.is_ok()))),
        };
        let space = entry.space.clone();
        let repair = if matches!(entry.status, Some(BacklogStatus::LoginExpired(_))) {
            Some(button(
                ("backlog-reconnect", index),
                "接続し直す",
                cx.listener(move |section, _, _, cx| section.connect(&space, cx)),
            ))
        } else if entry.status.is_some() && !entry.is_ok() {
            Some(button(
                ("backlog-edit", index),
                "キーを入れ直す",
                cx.listener(move |section, _, _, cx| section.edit_key(&space, cx)),
            ))
        } else {
            None
        };
        let (checked, deleted) = (entry.space.clone(), entry.space.clone());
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
                    .child(widgets::text(text, color).truncate().text_xs()),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap_2()
                    .child(button(
                        ("backlog-recheck", index),
                        "再確認",
                        ask(&self.state, move |state, cx| {
                            state.check_space(checked.clone(), cx)
                        }),
                    ))
                    .children(repair)
                    .child(button(
                        ("backlog-delete", index),
                        "削除",
                        ask(&self.state, move |state, cx| {
                            state.delete_space(deleted.clone(), cx)
                        }),
                    )),
            )
    }

    /// スペースを追加する欄の各行
    fn add_form(&self, cx: &Context<Self>) -> [Div; 7] {
        let row = |label: &'static str| {
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(div().w(px(110.)).flex_shrink_0().child(label))
        };
        let heading = |text: String| widgets::text(text, theme::MUTED).pt_2();
        [
            heading("スペースを追加（登録済みのスペースを入れると接続し直します）".into()),
            row("スペース").child(self.space.clone()),
            heading(format!(
                "ブラウザでログイン（OAuth）　リダイレクト先: {}",
                oauth::REDIRECT_URI
            )),
            row("client_id").child(self.client_id.clone()),
            row("client_secret")
                .child(self.client_secret.clone())
                .child(button(
                    "backlog-connect",
                    "接続",
                    cx.listener(|section, _, _, cx| section.connect_entered(cx)),
                )),
            heading("または API キーで登録".into()),
            row("API キー")
                .child(self.api_key.clone())
                .child(button(
                    "backlog-open-api",
                    "API キーを発行",
                    cx.listener(|section, _, _, cx| section.open_api_page(cx)),
                ))
                .child(button(
                    "backlog-save",
                    "登録して確認",
                    cx.listener(|section, _, _, cx| section.add_key(cx)),
                )),
        ]
    }

    /// 追加の途中なら、いま待っていること
    fn progress(&self, state: &BacklogState) -> Option<Div> {
        match state.adding() {
            Adding::Idle => None,
            Adding::CheckingKey => Some(div().child("API キーを確かめています…")),
            Adding::WaitingBrowser(_) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child("ブラウザで開いたページで許可してください…")
                    .child(button(
                        "backlog-cancel",
                        "やめる",
                        ask(&self.state, |state, _| state.cancel_login()),
                    )),
            ),
        }
    }
}

/// 登録したスペース全体のようす
fn summary(state: &BacklogState) -> (String, Option<bool>) {
    match state.spaces() {
        None => ("確認しています…".to_string(), None),
        Some(Err(e)) => (e.clone(), Some(false)),
        Some(Ok(spaces)) if spaces.is_empty() => (
            "スペースが登録されていません。下から追加してください".to_string(),
            Some(false),
        ),
        Some(Ok(spaces)) => {
            let ok = spaces.iter().filter(|s| s.is_ok()).count();
            let text = format!(
                "{} 個のスペースを登録しています（アクセスできるのは {ok} 個）",
                spaces.len()
            );
            (text, state.is_ok())
        }
    }
}

impl Render for BacklogSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cx: &Context<Self> = cx;
        let state = self.state.read(cx);
        let (text, ok) = summary(state);
        let spaces = state
            .spaces()
            .and_then(|spaces| spaces.as_ref().ok())
            .filter(|spaces| !spaces.is_empty())
            .map(|spaces| {
                let rows = spaces.iter().enumerate();
                div()
                    .flex()
                    .flex_col()
                    .rounded_md()
                    .bg(rgb(theme::INPUT))
                    .children(rows.map(|(i, entry)| self.space_row(i, entry, cx)))
            });
        section("Backlog", text, ok)
            .children(spaces)
            .children(self.add_form(cx))
            .children(self.progress(state))
            .children(
                state
                    .note()
                    .map(|note| widgets::text(note.clone(), theme::NG)),
            )
    }
}
