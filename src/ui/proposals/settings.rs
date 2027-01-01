//! 案件の設定の変更案を、項目ごとに選んで反映する欄。

use gpui::{ClickEvent, Context, Div, Window, div, prelude::*, px, rgb};

use crate::cases::{Case, Item, Proposal};
use crate::state::AppState;
use crate::ui::theme;
use crate::ui::widgets::{button, text};

pub struct SettingsProposal {
    state: AppState,
    proposal: Proposal,
    /// 反映するものとして選んであるか（変更案の項目と同じ並び）
    chosen: Vec<bool>,
}

impl SettingsProposal {
    pub fn new(state: AppState, proposal: Proposal, cx: &mut Context<Self>) -> Self {
        // 承認するまでに設定が変わったら、前後を出し直す
        cx.observe(&state.workspace, |_, _, cx| cx.notify())
            .detach();
        let chosen = proposal.items.iter().map(|item| !item.change.needs_care());
        Self {
            state,
            chosen: chosen.collect(),
            proposal,
        }
    }

    pub fn proposal(&self) -> &Proposal {
        &self.proposal
    }

    fn accept(&mut self, cx: &mut Context<Self>) {
        let (proposal, chosen) = (&self.proposal, &self.chosen);
        self.state
            .settings
            .update(cx, |state, cx| state.accept(proposal, chosen, cx));
    }

    fn decline(&mut self, cx: &mut Context<Self>) {
        let proposal = &self.proposal;
        self.state
            .settings
            .update(cx, |state, cx| state.decline(proposal, cx));
    }

    fn item(&self, i: usize, item: &Item, case: &Case, cx: &Context<Self>) -> Div {
        let Some(preview) = item.change.preview(case) else {
            return text(
                "この項目の対象は、案件から外れました。反映しません",
                theme::MUTED,
            )
            .text_sm();
        };
        let on = self.chosen[i];
        let value = |label: &'static str, value: String, color: u32| {
            div()
                .flex()
                .gap_2()
                .text_sm()
                .child(text(label, theme::MUTED).flex_shrink_0().w(px(56.)))
                .child(text(value, color).flex_1().min_w_0())
        };
        let same = preview.is_same();
        let notes = preview.also.into_iter().chain(item.note.clone());
        let row = div()
            .id(("settings-item", i))
            .flex()
            .gap_3()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(if on { theme::FOCUS } else { theme::MUTED }))
            .bg(rgb(if on { theme::TARGET } else { theme::INPUT }))
            .cursor_pointer()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.chosen[i] = !view.chosen[i];
                cx.notify();
            }))
            .child(
                text(if on { "✓" } else { "" }, theme::OK)
                    .flex_shrink_0()
                    .w(px(16.)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(text(preview.title, theme::TEXT))
                    .child(value("変更前", preview.before, theme::MUTED))
                    .child(value("変更後", preview.after, theme::TEXT))
                    .children(same.then(|| {
                        text("いまは、もう同じ設定になっています", theme::MUTED).text_xs()
                    }))
                    .children(notes.map(|note| text(note, theme::NOTICE).text_xs())),
            );
        div().child(row)
    }
}

impl Render for SettingsProposal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let case = self.state.workspace.read(cx).cases();
        let case = case.get(self.proposal.case_id);
        let items = self.proposal.items.iter().enumerate();
        let any = case.is_some() && self.chosen.contains(&true);
        // 2 度押しで、詰まってきた次の変更案まで承認しないようにする
        let once = |work: fn(&mut Self, &mut Context<Self>)| {
            cx.listener(move |view, event: &ClickEvent, _, cx| {
                if event.click_count() == 1 {
                    work(view, cx);
                }
            })
        };
        div()
            .id(("settings-proposal", self.proposal.case_id as usize))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::NOTICE))
            .child(text(
                match case {
                    Some(case) => format!(
                        "Claude Code から、案件「{}」の設定の変更を頼まれています",
                        case.name
                    ),
                    None => "設定の変更を頼まれた案件は、もうありません".to_string(),
                },
                theme::NOTICE,
            ))
            .children(case.map(|case| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        text(
                            "反映するものを、押して選んでください。閲覧範囲と、いまの設定を外すものは、はじめは選んでいません。",
                            theme::MUTED,
                        )
                        .text_xs(),
                    )
                    .children(items.map(|(i, item)| self.item(i, item, case, cx)))
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .children(
                        any.then(|| button("settings-accept", "選んだものを反映", once(Self::accept))),
                    )
                    .child(button("settings-decline", "すべて断る", once(Self::decline))),
            )
    }
}
