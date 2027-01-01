//! 作業場所での Claude Code とエディタの起動と、その設定。

use gpui::{Context, EventEmitter};

use super::run_in_background;
use crate::launch::{self, ClaudeIn, Editor, Settings};
use crate::local::Location;

/// 起動した（できなかったときは、その理由）
pub struct Launched(pub Option<String>);

pub struct LaunchState {
    settings: Settings,
    /// この PC にあるエディタ
    editors: Vec<Editor>,
    /// 設定を読めなかったか、保存できなかった理由
    error: Option<String>,
    /// 設定のファイルを読めなかった（上書きしないよう、変更を止める）
    broken: bool,
}

impl EventEmitter<Launched> for LaunchState {}

impl LaunchState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let loaded = launch::load();
        let mut state = Self {
            broken: loaded.is_err(),
            error: loaded.as_ref().err().cloned(),
            settings: loaded.unwrap_or_default(),
            editors: Vec::new(),
        };
        state.find_editors(cx);
        state
    }

    /// この PC にあるエディタを調べ直す
    pub fn find_editors(&mut self, cx: &mut Context<Self>) {
        run_in_background(
            cx,
            || {
                let editors = Editor::ALL.into_iter();
                editors.filter(|editor| editor.find().is_some()).collect()
            },
            |state, editors, _| state.editors = editors,
        );
    }

    pub fn claude_in(&self) -> ClaudeIn {
        self.settings.claude_in
    }

    pub fn has(&self, editor: Editor) -> bool {
        self.editors.contains(&editor)
    }

    /// 使うエディタ。選んだものがこの PC になければ、あるもの
    pub fn editor(&self) -> Option<Editor> {
        let chosen = self.settings.editor.filter(|editor| self.has(*editor));
        chosen.or_else(|| self.editors.first().copied())
    }

    pub fn error(&self) -> Option<&String> {
        self.error.as_ref()
    }

    pub fn set_claude_in(&mut self, claude_in: ClaudeIn, cx: &mut Context<Self>) {
        self.edit(|settings| settings.claude_in = claude_in, cx);
    }

    pub fn set_editor(&mut self, editor: Editor, cx: &mut Context<Self>) {
        self.edit(|settings| settings.editor = Some(editor), cx);
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        // 読めなかった理由を出したままにして、変更を断る
        if !self.broken {
            edit(&mut self.settings);
            self.error = launch::save(&self.settings).err();
            cx.notify();
        }
    }

    pub fn open_claude(&mut self, location: Location, cx: &mut Context<Self>) {
        let claude_in = self.settings.claude_in;
        Self::launch(move || launch::open_claude(&location, claude_in), cx);
    }

    pub fn open_editor(&mut self, location: Location, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor() {
            Self::launch(move || editor.open(&location), cx);
        }
    }

    fn launch(work: impl FnOnce() -> Result<(), String> + Send + 'static, cx: &mut Context<Self>) {
        run_in_background(cx, work, |_, result, cx| {
            cx.emit(Launched(result.err()));
        });
    }
}
