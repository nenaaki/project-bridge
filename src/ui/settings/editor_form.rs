//! エディタを足すか、変える欄。「決定」を押すまでは保存しない。

use gpui::{Context, Entity, EventEmitter, Window, div, prelude::*, px, rgb};

use crate::launch::Editor;
use crate::state::LaunchState;
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::theme;
use crate::ui::widgets::{button, text};

/// 欄の用が済んだ（決めた・やめた）
pub struct Done;

pub struct EditorForm {
    state: Entity<LaunchState>,
    /// 変える前の名前（足すときは None）
    old: Option<String>,
    name: Entity<TextInput>,
    windows: Entity<TextInput>,
    wsl: Entity<TextInput>,
    error: Option<String>,
}

impl EventEmitter<Done> for EditorForm {}

impl EditorForm {
    pub fn new(
        state: Entity<LaunchState>,
        editor: Option<&Editor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |placeholder, value: Option<&String>| {
            let input = cx.new(|cx| TextInput::new(placeholder, cx));
            let value = value.map_or("", |value| value.as_str());
            input.update(cx, |input, cx| input.start(value, window, cx));
            cx.subscribe(&input, |form: &mut Self, _, event, cx| match event {
                InputEvent::Changed => {}
                InputEvent::Submitted => form.finish(cx),
                InputEvent::Cancelled => cx.emit(Done),
            })
            .detach();
            input
        };
        // 最後に作ったものが、キー入力を受ける
        let wsl = input(
            "例: edit --remote wsl+{distro} {path}",
            editor.and_then(|e| e.wsl.as_ref()),
        );
        let windows = input("例: edit {path}", editor.and_then(|e| e.windows.as_ref()));
        let name = input("ボタンに出す名前", editor.map(|e| &e.name));
        Self {
            state,
            old: editor.map(|e| e.name.clone()),
            name,
            windows,
            wsl,
            error: None,
        }
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let editor = Editor::new(
            self.name.read(cx).value(),
            self.windows.read(cx).value(),
            self.wsl.read(cx).value(),
        );
        let saved = editor.and_then(|editor| {
            self.state.update(cx, |state, cx| {
                state.save_editor(self.old.as_deref(), editor, cx)
            })
        });
        match saved {
            Ok(()) => cx.emit(Done),
            Err(e) => {
                self.error = Some(e);
                cx.notify();
            }
        }
    }
}

impl Render for EditorForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = |label: &'static str, input: &Entity<TextInput>| {
            let label = text(label, theme::MUTED).w(px(130.)).flex_shrink_0();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(label.text_sm())
                .child(div().flex_1().min_w_0().child(input.clone()))
        };
        let note = "{path} は作業場所のパスに、{distro} は WSL のディストリビューションの名前に置き換わります。使わない側は空にします。空白を含むパスは \" で囲みます。";
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::NOTICE))
            .child(row("名前", &self.name))
            .child(row("Windows のコマンド", &self.windows))
            .child(row("WSL のコマンド", &self.wsl))
            .child(text(note, theme::MUTED).text_xs())
            .children(self.error.clone().map(|e| text(e, theme::NG).text_sm()))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button(
                        "editor-ok",
                        "決定",
                        cx.listener(|form, _, _, cx| form.finish(cx)),
                    ))
                    .child(button(
                        "editor-cancel",
                        "やめる",
                        cx.listener(|_, _, _, cx| cx.emit(Done)),
                    )),
            )
    }
}
