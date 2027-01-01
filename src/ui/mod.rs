//! 画面。状態は `state` にあり、ここには表示と、選びかけ・入力しかけのものだけを置く。

mod case;
mod knowledge;
mod proposals;
mod scroll;
mod settings;
mod text_input;
mod theme;
mod widgets;

use gpui::{Context, Div, Entity, Window, div, prelude::*, rgb};

use crate::state::{AppState, BacklogSpace};
use case::CaseView;
use proposals::Proposals;
use scroll::SharedWheel;
use settings::SettingsView;
use widgets::{button, mark};

/// メインウィンドウの中身。上の帯と、案件か接続の設定のどちらかを出す
pub struct MainView {
    state: AppState,
    case: Entity<CaseView>,
    settings: Entity<SettingsView>,
    proposals: Entity<Proposals>,
    /// 接続の設定の画面を出しているか（false なら案件の画面）
    show_settings: bool,
    wheel: SharedWheel,
}

impl MainView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let state = AppState::new(cx);
        let wheel = SharedWheel::default();
        // サービスの状態は、上の帯とトレイに出す
        cx.observe(&state.claude, |_, _, cx| cx.notify()).detach();
        cx.observe(&state.claude_code, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&state.github, |_, _, cx| cx.notify()).detach();
        cx.observe(&state.backlog, |_, _, cx| cx.notify()).detach();
        // 頼まれたものを承認する欄を、出したり消したりする
        cx.observe(&state.launch, |_, _, cx| cx.notify()).detach();
        cx.observe(&state.settings, |_, _, cx| cx.notify()).detach();
        Self {
            case: cx.new(|cx| CaseView::new(state.clone(), wheel.clone(), cx)),
            settings: cx.new(|cx| SettingsView::new(state.clone(), cx)),
            proposals: cx.new(|cx| Proposals::new(state.clone(), cx)),
            show_settings: false,
            state,
            wheel,
        }
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// トレイアイコンのツールチップに出す一覧（Windows の上限 127 文字に収まる長さ）
    pub fn tray_tooltip(&self, cx: &gpui::App) -> String {
        let spaces = self.state.backlog.read(cx).spaces();
        let states = self.state.service_states(cx).map(|(name, ok)| {
            // Backlog のスペースが 2 つ以上なら「使える数/登録数」も出す
            let count = match spaces {
                Some(Ok(spaces)) if name == "Backlog" && ok.is_some() && spaces.len() > 1 => {
                    let ok = spaces.iter().filter(|s| BacklogSpace::is_ok(s)).count();
                    format!(" {ok}/{}", spaces.len())
                }
                _ => String::new(),
            };
            format!("{name} {}{count}", mark(ok))
        });
        format!("project-bridge\n{}", states.join("  "))
    }

    fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.show_settings = !self.show_settings;
        // 登録したあとに開き直したとき、いまの状態が出るようにする
        if self.show_settings {
            self.state
                .claude_code
                .update(cx, |claude_code, cx| claude_code.check_all(cx));
            self.state
                .launch
                .update(cx, |launch, cx| launch.find_editors(cx));
        }
        cx.notify();
    }

    /// 画面の一番上。サービスの状態と、画面の切り替え
    fn top_bar(&self, cx: &Context<Self>) -> Div {
        let states = self.state.service_states(cx);
        let failed = self.state.claude_code.read(cx).listening().is_err();
        let label = if self.show_settings {
            "案件に戻る"
        } else {
            "接続の設定"
        };
        div()
            .flex()
            .items_center()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .gap_4()
                    .children(states.map(|(name, ok)| {
                        widgets::text(format!("{name} {}", mark(ok)), theme::of_state(ok))
                    }))
                    .children(failed.then(|| widgets::text("Claude Code 連携 ✗", theme::NG))),
            )
            .child(button(
                "toggle-settings",
                label,
                cx.listener(|view, _, _, cx| view.toggle_settings(cx)),
            ))
    }
}

impl Render for MainView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 中身がウィンドウより長くなったら、全体をスクロールできるようにする
        let root = div()
            .id("root")
            .overflow_y_scroll()
            .track_scroll(self.wheel.borrow().page())
            .on_scroll(scroll::page_scrolled(&self.wheel))
            .flex()
            .flex_col()
            .gap_4()
            .size_full()
            .p_6()
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::TEXT))
            .child(self.top_bar(cx));
        let proposed = !self.proposals.read(cx).is_empty(cx);
        let root = root.children(proposed.then(|| self.proposals.clone()));
        if self.show_settings {
            root.child(self.settings.clone())
        } else {
            root.child(self.case.clone())
        }
    }
}
