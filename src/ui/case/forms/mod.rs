//! 案件の画面で開く欄（足すものを選ぶ・使い方・作業報告・共有フォルダの変数名・名前・削除の確認）。
//! 同時に開くのは 1 つだけ。

mod picker;
mod report;
mod share_name;
mod usage;

use gpui::{
    AnyElement, App, Context, Div, Entity, EventEmitter, Subscription, Window, div, prelude::*, rgb,
};

use super::drag::Item;
use crate::cases::ProjectRef;
use crate::state::{AppState, ShareAdded};
use crate::ui::scroll::SharedWheel;
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::theme;
use picker::Picker;
pub use picker::Picking;
use report::ReportForm;
use share_name::ShareNameForm;
use usage::UsageForm;

/// 開いている欄
pub enum OpenForm {
    None,
    Picking(Entity<Picker>),
    Usage(Entity<UsageForm>),
    Report(Entity<ReportForm>),
    /// 共有フォルダの変数名。図の箱の中に出す
    ShareName(Entity<ShareNameForm>),
    /// 案件の名前を変えている
    Renaming(Entity<TextInput>),
    /// 案件を消してよいかを確かめている
    Deleting,
}

/// 図に伝えること
pub enum FormsEvent {
    /// 選びかけのものをやめる
    Reset,
    /// 選ぶ欄の行を、つかんで動かし始めた
    DragStarted(Item),
}

/// 欄の用が済んだ（決めた・やめた）
struct Done;

pub struct CaseForms {
    state: AppState,
    wheel: SharedWheel,
    open: OpenForm,
    /// 開いている欄からの知らせ
    subscriptions: Vec<Subscription>,
}

impl EventEmitter<FormsEvent> for CaseForms {}

impl CaseForms {
    pub fn new(state: AppState, wheel: SharedWheel, cx: &mut Context<Self>) -> Self {
        // フォルダを選んだ流れのまま、名前を付けられるようにする。ほかの欄を開いていたら、じゃましない
        cx.subscribe(
            &state.workspace,
            |forms, workspace, added: &ShareAdded, cx| {
                let case = workspace.read(cx).current_case();
                let shown = case.is_some_and(|case| case.shares.contains(&added.0));
                if shown && matches!(forms.open, OpenForm::None) {
                    forms.start_share_name(&added.0, cx);
                }
            },
        )
        .detach();
        Self {
            state,
            wheel,
            open: OpenForm::None,
            subscriptions: Vec::new(),
        }
    }

    pub fn open(&self) -> &OpenForm {
        &self.open
    }

    /// 図の上に出す欄（なければ None）。開いている間に案件から外したものは出さない
    pub fn panel(&self, cx: &App) -> Option<AnyElement> {
        match &self.open {
            OpenForm::Picking(form) => Some(form.clone().into_any_element()),
            OpenForm::Usage(form) if form.read(cx).is_in_case(cx) => {
                Some(form.clone().into_any_element())
            }
            OpenForm::Report(form) if form.read(cx).is_in_case(cx) => {
                Some(form.clone().into_any_element())
            }
            _ => None,
        }
    }

    /// 変数名を入力している共有フォルダの欄
    pub fn share_name(&self) -> Option<&Entity<ShareNameForm>> {
        match &self.open {
            OpenForm::ShareName(form) => Some(form),
            _ => None,
        }
    }

    fn set(&mut self, open: OpenForm, subscriptions: Vec<Subscription>, cx: &mut Context<Self>) {
        self.open = open;
        self.subscriptions = subscriptions;
        cx.notify();
    }

    /// 開いている欄だけを閉じる（注意は残す）
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.set(OpenForm::None, Vec::new(), cx);
    }

    /// 選びかけ・入力しかけのものをやめ、注意も消す
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.dismiss(cx);
        self.state
            .workspace
            .update(cx, |workspace, cx| workspace.set_note(None, cx));
        cx.emit(FormsEvent::Reset);
    }

    /// 用が済んだら閉じる
    fn close_when_done<T: EventEmitter<Done>>(
        form: &Entity<T>,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe(form, |forms, _, _: &Done, cx| forms.dismiss(cx))
    }

    pub fn start_picking(&mut self, picking: Picking, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        let (state, wheel) = (self.state.clone(), self.wheel.clone());
        let picker = cx.new(|cx| Picker::new(state, wheel, picking, window, cx));
        let subscriptions = vec![
            Self::close_when_done(&picker, cx),
            cx.subscribe(&picker, |_, _, item: &Item, cx| {
                cx.emit(FormsEvent::DragStarted(item.clone()))
            }),
        ];
        self.set(OpenForm::Picking(picker), subscriptions, cx);
    }

    pub fn start_usage(
        &mut self,
        project: &ProjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close(cx);
        let workspace = self.state.workspace.clone();
        let form = cx.new(|cx| UsageForm::new(workspace, project.clone(), window, cx));
        let subscriptions = vec![Self::close_when_done(&form, cx)];
        self.set(OpenForm::Usage(form), subscriptions, cx);
    }

    pub fn start_report(&mut self, repo_id: u64, cx: &mut Context<Self>) {
        self.close(cx);
        let workspace = self.state.workspace.clone();
        let form = cx.new(|_| ReportForm::new(workspace, repo_id));
        let subscriptions = vec![Self::close_when_done(&form, cx)];
        self.set(OpenForm::Report(form), subscriptions, cx);
    }

    pub fn start_share_name(&mut self, share: &str, cx: &mut Context<Self>) {
        self.close(cx);
        let workspace = self.state.workspace.clone();
        let wheel = self.wheel.clone();
        let form = cx.new(|cx| ShareNameForm::new(workspace, share.into(), wheel, cx));
        let subscriptions = vec![
            Self::close_when_done(&form, cx),
            // 箱の高さが変わるので、図も描き直す
            cx.observe(&form, |_, _, cx| cx.notify()),
        ];
        self.set(OpenForm::ShareName(form), subscriptions, cx);
    }

    /// 案件の名前を変える。案件を足した直後にも使うので、保存できなかった注意は消さない
    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let case = self.state.workspace.read(cx).current_case();
        let Some(name) = case.map(|case| case.name.clone()) else {
            return;
        };
        let input = cx.new(|cx| TextInput::new("案件の名前", cx));
        input.update(cx, |input, cx| input.start(&name, window, cx));
        let subscriptions = vec![cx.subscribe(&input, |forms, _, event, cx| match event {
            InputEvent::Changed => {}
            InputEvent::Submitted => forms.finish_rename(cx),
            InputEvent::Cancelled => forms.dismiss(cx),
        })];
        self.set(OpenForm::Renaming(input), subscriptions, cx);
    }

    pub fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let OpenForm::Renaming(input) = &self.open else {
            return;
        };
        let name = input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.state.workspace.update(cx, |workspace, cx| {
                workspace.set_note(Some("案件の名前を入れてください".into()), cx)
            });
            return;
        }
        self.dismiss(cx);
        self.state.workspace.update(cx, |workspace, cx| {
            workspace.edit_current(|cases, id| cases.rename(id, &name), cx)
        });
    }

    /// 案件を消してよいかを確かめる
    pub fn ask_delete(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
        self.set(OpenForm::Deleting, Vec::new(), cx);
    }

    pub fn delete_case(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
        let workspace = &self.state.workspace;
        let id = workspace.read(cx).current_case().map(|case| case.id);
        workspace.update(cx, |workspace, cx| workspace.remove_case(cx));
        // 断られて残ったときは、予定も残す
        if let Some(id) = id
            && self.state.workspace.read(cx).cases().get(id).is_none()
        {
            self.state
                .schedules
                .update(cx, |schedules, cx| schedules.remove_case(id, cx));
        }
    }
}

/// 図の上に出す、選ぶ・変えるための欄の枠
fn form_box() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::NOTICE))
}

/// 欄の題。長ければ後ろを省く
fn form_title(text: String) -> Div {
    div().flex_1().min_w_0().truncate().child(text)
}
