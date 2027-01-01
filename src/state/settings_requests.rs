//! Claude Code から頼まれ、利用者の承認を待っている、案件の設定の変更案。保存はしない。

use async_channel::Receiver;
use gpui::{Context, Entity, EventEmitter};

use super::Workspace;
use crate::cases::{Outcome, Proposal};

/// Claude Code から、案件の設定の変更を頼まれた
pub struct SettingsProposed;

pub struct SettingsRequests {
    workspace: Entity<Workspace>,
    /// 案件ごとに 1 つまで
    waiting: Vec<Proposal>,
}

impl EventEmitter<SettingsProposed> for SettingsRequests {}

impl SettingsRequests {
    pub fn new(
        workspace: Entity<Workspace>,
        proposals: Receiver<Proposal>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            while let Ok(proposal) = proposals.recv().await {
                if this
                    .update(cx, |state, cx| state.add(proposal, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            workspace,
            waiting: Vec::new(),
        }
    }

    pub fn waiting(&self) -> &[Proposal] {
        &self.waiting
    }

    /// 同じ案件の前の変更案は、置き換える
    fn add(&mut self, proposal: Proposal, cx: &mut Context<Self>) {
        self.waiting.retain(|p| p.case_id != proposal.case_id);
        self.waiting.push(proposal);
        cx.emit(SettingsProposed);
        cx.notify();
    }

    /// 選ばれたものを反映する。`chosen` は変更案の項目と同じ並び。
    /// 画面に出していたものが、もう待っていなければ（置き換わったなど）何もしない
    pub fn accept(&mut self, proposal: &Proposal, chosen: &[bool], cx: &mut Context<Self>) {
        if !self.remove(proposal, cx) {
            return;
        }
        let outcome = self.workspace.update(cx, |workspace, cx| {
            let mut answers = None;
            workspace.edit(|cases| answers = Some(proposal.apply(cases, chosen)), cx);
            // 変更を断られたか、保存できなかったときは、理由が注意に出ている
            match (answers, workspace.note()) {
                (Some(answers), None) => Outcome::Answered(answers),
                (_, note) => Outcome::Failed(note.cloned().unwrap_or_default()),
            }
        });
        proposal.answer(outcome);
    }

    pub fn decline(&mut self, proposal: &Proposal, cx: &mut Context<Self>) {
        if self.remove(proposal, cx) {
            proposal.answer(Outcome::Declined);
        }
    }

    fn remove(&mut self, proposal: &Proposal, cx: &mut Context<Self>) -> bool {
        let count = self.waiting.len();
        self.waiting.retain(|p| !p.is(proposal));
        cx.notify();
        self.waiting.len() < count
    }
}
