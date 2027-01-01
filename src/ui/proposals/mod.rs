//! Claude Code から頼まれたものを承認する欄。どの画面でも一番上に出す。

mod editors;
mod settings;

use gpui::{App, Context, Entity, Window, div, prelude::*};

use crate::cases::Proposal;
use crate::state::AppState;
use editors::EditorProposals;
use settings::SettingsProposal;

pub struct Proposals {
    state: AppState,
    editors: Entity<EditorProposals>,
    /// 設定の変更案ごとの欄（選びかけのものを持つ）
    settings: Vec<Entity<SettingsProposal>>,
}

impl Proposals {
    pub fn new(state: AppState, cx: &mut Context<Self>) -> Self {
        cx.observe(&state.settings, |view, _, cx| view.follow(cx))
            .detach();
        Self {
            editors: cx.new(|cx| EditorProposals::new(state.launch.clone(), cx)),
            settings: Vec::new(),
            state,
        }
    }

    /// 承認を待っているものがあるか
    pub fn is_empty(&self, cx: &App) -> bool {
        self.state.launch.read(cx).proposals().is_empty()
            && self.state.settings.read(cx).waiting().is_empty()
    }

    /// 待っている変更案に合わせて、欄を足したり消したりする。残るものの選びかけは保つ
    fn follow(&mut self, cx: &mut Context<Self>) {
        let waiting: Vec<Proposal> = self.state.settings.read(cx).waiting().to_vec();
        let mut old = std::mem::take(&mut self.settings);
        for proposal in waiting {
            let found = old
                .iter()
                .position(|view| view.read(cx).proposal().is(&proposal));
            self.settings.push(match found {
                Some(i) => old.swap_remove(i),
                None => cx.new(|cx| SettingsProposal::new(self.state.clone(), proposal, cx)),
            });
        }
        cx.notify();
    }
}

impl Render for Proposals {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editors = !self.state.launch.read(cx).proposals().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(editors.then(|| self.editors.clone()))
            .children(self.settings.clone())
    }
}
