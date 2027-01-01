//! 作業場所での Claude Code とエディタの起動と、その設定。

use std::collections::HashSet;

use async_channel::Receiver;
use gpui::{Context, EventEmitter};

use super::run_in_background;
use crate::launch::{self, ClaudeIn, Editor, Settings};
use crate::local::Location;

/// 起動した（できなかったときは、その理由）
pub struct Launched(pub Option<String>);

/// Claude Code から、エディタの登録を頼まれた
pub struct EditorProposed;

pub struct LaunchState {
    settings: Settings,
    /// プログラムがこの PC にあるコマンド
    installed: HashSet<String>,
    /// Claude Code から頼まれ、利用者の承認を待っているエディタ。保存はしない
    proposals: Vec<Editor>,
    /// 設定を読めなかったか、保存できなかった理由
    error: Option<String>,
    /// 設定のファイルを読めなかった（上書きしないよう、変更を止める）
    broken: bool,
}

impl EventEmitter<Launched> for LaunchState {}
impl EventEmitter<EditorProposed> for LaunchState {}

impl LaunchState {
    pub fn new(proposals: Receiver<Editor>, cx: &mut Context<Self>) -> Self {
        let loaded = launch::load();
        let mut state = Self {
            broken: loaded.is_err(),
            error: loaded.as_ref().err().cloned(),
            settings: loaded.unwrap_or_default(),
            installed: HashSet::new(),
            proposals: Vec::new(),
        };
        state.find_editors(cx);
        cx.spawn(async move |this, cx| {
            while let Ok(editor) = proposals.recv().await {
                if this
                    .update(cx, |state, cx| state.propose(editor, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        state
    }

    /// 登録したエディタのうち、この PC にあるものを調べ直す
    pub fn find_editors(&mut self, cx: &mut Context<Self>) {
        let editors = self.settings.editors.iter();
        let commands: Vec<String> = editors
            .flat_map(Editor::commands)
            .map(|(_, command)| command.to_string())
            .collect();
        run_in_background(
            cx,
            || {
                let commands = commands.into_iter();
                commands.filter(|c| launch::is_installed(c)).collect()
            },
            |state, installed, _| state.installed = installed,
        );
    }

    pub fn claude_in(&self) -> ClaudeIn {
        self.settings.claude_in
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// コマンドのプログラムが、この PC にあるか
    pub fn has(&self, command: &str) -> bool {
        self.installed.contains(command)
    }

    /// 選んであるエディタ。選んでいなければ、使える最初のもの
    pub fn editor(&self) -> Option<&Editor> {
        let chosen = self.settings.editor.as_deref();
        chosen
            .and_then(|name| self.settings.find_editor(name))
            .or_else(|| {
                let mut editors = self.settings.editors.iter();
                editors.find(|editor| editor.commands().any(|(_, command)| self.has(command)))
            })
    }

    /// その場所を開くエディタ。選んだものでは開けなければ、開ける最初のもの
    pub fn editor_for(&self, location: &Location) -> Option<&Editor> {
        let opens = |editor: &&Editor| {
            let command = editor.command_for(location);
            command.is_some_and(|command| self.has(command))
        };
        let chosen = self.editor().filter(opens);
        chosen.or_else(|| self.settings.editors.iter().find(opens))
    }

    pub fn proposals(&self) -> &[Editor] {
        &self.proposals
    }

    pub fn error(&self) -> Option<&String> {
        self.error.as_ref()
    }

    pub fn set_claude_in(&mut self, claude_in: ClaudeIn, cx: &mut Context<Self>) {
        self.edit(|settings| settings.claude_in = claude_in, cx);
    }

    pub fn choose_editor(&mut self, name: &str, cx: &mut Context<Self>) {
        self.edit(|settings| settings.editor = Some(name.to_string()), cx);
    }

    /// エディタを足すか、`old` という名前のものを変える
    pub fn save_editor(
        &mut self,
        old: Option<&str>,
        editor: Editor,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let same = self.settings.find_editor(&editor.name);
        if same.is_some_and(|same| !old.is_some_and(|old| same.is_named(old))) {
            return Err(format!("{} という名前のエディタがあります", editor.name));
        }
        match old {
            Some(old) => self.edit(|settings| settings.change_editor(old, editor), cx),
            None => self.edit(|settings| settings.put_editor(editor), cx),
        }
        self.error.clone().map_or(Ok(()), Err)
    }

    pub fn remove_editor(&mut self, name: &str, cx: &mut Context<Self>) {
        self.edit(|settings| settings.remove_editor(name), cx);
    }

    /// 最初から登録してあったもののうち、いまないものを戻す
    pub fn restore_presets(&mut self, cx: &mut Context<Self>) {
        self.edit(
            |settings| settings.editors.extend(settings.missing_presets()),
            cx,
        );
    }

    fn propose(&mut self, editor: Editor, cx: &mut Context<Self>) {
        self.proposals.retain(|p| !p.is_named(&editor.name));
        self.proposals.push(editor);
        cx.emit(EditorProposed);
        cx.notify();
    }

    /// 頼まれた登録を承認する。画面に出していたものと同じときだけ登録する
    pub fn accept(&mut self, editor: &Editor, choose: bool, cx: &mut Context<Self>) {
        if self.broken || !self.proposals.contains(editor) {
            return;
        }
        self.proposals.retain(|p| p != editor);
        self.edit(
            |settings| {
                settings.put_editor(editor.clone());
                if choose {
                    settings.editor = Some(editor.name.clone());
                }
            },
            cx,
        );
    }

    pub fn decline(&mut self, editor: &Editor, cx: &mut Context<Self>) {
        self.proposals.retain(|p| p != editor);
        cx.notify();
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        // 読めなかった理由を出したままにして、変更を断る
        if !self.broken {
            edit(&mut self.settings);
            self.error = launch::save(&self.settings).err();
            self.find_editors(cx);
            cx.notify();
        }
    }

    pub fn open_claude(&mut self, location: Location, cx: &mut Context<Self>) {
        let claude_in = self.settings.claude_in;
        Self::launch(move || launch::open_claude(&location, claude_in), cx);
    }

    pub fn open_editor(&mut self, location: Location, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor_for(&location).cloned() {
            Self::launch(move || editor.open(&location), cx);
        }
    }

    fn launch(work: impl FnOnce() -> Result<(), String> + Send + 'static, cx: &mut Context<Self>) {
        run_in_background(cx, work, |_, result, cx| {
            cx.emit(Launched(result.err()));
        });
    }
}
