//! 作業場所で、Claude Code とエディタを起動する。
//!
//! 起動するのは、利用者がボタンを押したときだけ。指示文は渡さず、起動したあとのことには関わらない
//! （決まった時刻にプロンプトを実行するのは、別の仕組みの `schedule`）。

mod editor;

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::local::Location;
use crate::store;
pub use editor::{Editor, is_installed};

/// 保存ファイルの形の版（形を変えたら上げて、読むときに移し替える）
const FILE_VERSION: u32 = 2;
const FILE_NAME: &str = "launch.json";
/// エラー文に出す、ファイルの中身の名前
const FILE_LABEL: &str = "起動の設定";

const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Windows の作業場所で、Claude Code をどこに開くか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClaudeIn {
    #[default]
    Terminal,
    Desktop,
}

impl ClaudeIn {
    pub const ALL: [Self; 2] = [Self::Terminal, Self::Desktop];

    pub fn name(self) -> &'static str {
        match self {
            Self::Terminal => "ターミナル",
            Self::Desktop => "デスクトップアプリ",
        }
    }
}

/// 起動の設定
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub claude_in: ClaudeIn,
    /// 登録したエディタ。同じ名前のものは 1 つだけ
    pub editors: Vec<Editor>,
    /// 使うエディタの名前。None なら、使える最初のもの
    pub editor: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            claude_in: ClaudeIn::default(),
            editors: Editor::presets(),
            editor: None,
        }
    }
}

impl Settings {
    pub fn find_editor(&self, name: &str) -> Option<&Editor> {
        self.editors.iter().find(|editor| editor.is_named(name))
    }

    /// エディタを登録する。同じ名前のものがあれば置き換える
    pub fn put_editor(&mut self, editor: Editor) {
        let name = editor.name.clone();
        self.change_editor(&name, editor);
    }

    /// `old` という名前のエディタを置き換える（なければ足す）。選んであるものは、選んだままにする
    pub fn change_editor(&mut self, old: &str, editor: Editor) {
        if self.editor.as_deref() == self.find_editor(old).map(|e| e.name.as_str()) {
            self.editor = self.editor.is_some().then(|| editor.name.clone());
        }
        match self.editors.iter_mut().find(|e| e.is_named(old)) {
            Some(found) => *found = editor,
            None => self.editors.push(editor),
        }
    }

    pub fn remove_editor(&mut self, name: &str) {
        self.editors.retain(|editor| !editor.is_named(name));
        // 同じ名前のものをあとで足しても、選んだことにはしない
        let chosen = self.editor.take();
        self.editor = chosen.filter(|chosen| self.find_editor(chosen).is_some());
    }

    /// 最初から登録してあったもののうち、いまないもの
    pub fn missing_presets(&self) -> Vec<Editor> {
        let mut presets = Editor::presets();
        presets.retain(|preset| self.find_editor(&preset.name).is_none());
        presets
    }
}

/// 保存ファイルの中身
#[derive(Serialize, Deserialize)]
struct SettingsFile {
    version: u32,
    claude_in: ClaudeIn,
    /// 版 1 にはない
    editors: Option<Vec<Editor>>,
    editor: Option<String>,
}

/// 保存した設定を読む（なければ既定のもの）
pub fn load() -> Result<Settings, String> {
    load_from(&store::path(FILE_NAME)?)
}

pub fn save(settings: &Settings) -> Result<(), String> {
    save_to(settings, &store::path(FILE_NAME)?)
}

fn load_from(path: &Path) -> Result<Settings, String> {
    let Some(file) = store::read_json::<SettingsFile>(path, FILE_LABEL)? else {
        return Ok(Settings::default());
    };
    store::check_version(file.version, FILE_VERSION, FILE_LABEL)?;
    // 版 1 のエディタは、決まった 2 つから選ぶものだった
    let editor = match file.editor.as_deref() {
        Some("vscode") if file.version == 1 => Some("VS Code".into()),
        Some("zed") if file.version == 1 => Some("Zed".into()),
        _ => file.editor,
    };
    Ok(Settings {
        claude_in: file.claude_in,
        editors: file.editors.unwrap_or_else(Editor::presets),
        editor,
    })
}

fn save_to(settings: &Settings, path: &Path) -> Result<(), String> {
    let file = SettingsFile {
        version: FILE_VERSION,
        claude_in: settings.claude_in,
        editors: Some(settings.editors.clone()),
        editor: settings.editor.clone(),
    };
    store::write_json(path, FILE_LABEL, &file)
}

/// WSL の中で動かすもの。Claude Code を終えてもシェルを残し、エラーを読めるようにする。
/// claude の探し方は `claude::clients` と同じ（ログインシェルを通し、Windows の claude は数えない）
const WSL_SCRIPT: &str = r#"s=${SHELL:-/bin/sh}
p=$("$s" -lic 'command -v claude' 2>/dev/null | tail -n 1)
case "$p" in
''|/mnt/*) echo 'この WSL には Claude Code が入っていません';;
*) "$s" -lic claude;;
esac
exec "$s" -l"#;

/// Claude Code を始める（UI スレッドでは呼ばない）。止まっている WSL は起動する
pub fn open_claude(location: &Location, claude_in: ClaudeIn) -> Result<(), String> {
    let path = match location {
        Location::Wsl { distro, path } => {
            let mut command = Command::new("wsl.exe");
            command.args(["-d", distro, "--cd", path, "--exec", "sh", "-c", WSL_SCRIPT]);
            return spawn(command, CREATE_NEW_CONSOLE, "WSL");
        }
        Location::Windows { path } => claude_folder(path)?,
    };
    let run = match claude_in {
        // 終えても窓を残し、エラーを読めるようにする
        ClaudeIn::Terminal => ["/k", "claude"],
        // 出力を受け取る呼び方をすると断られるので、窓を出して呼ぶ。開けたら窓は閉じる
        ClaudeIn::Desktop => ["/c", "claude --desktop || pause"],
    };
    // 新しいコンソールは、利用者が既定にしているターミナルで開く
    let mut command = Command::new("cmd.exe");
    command.args(run).current_dir(path);
    spawn(command, CREATE_NEW_CONSOLE, "ターミナル")
}

/// Windows の Claude Code を始められるフォルダかを確かめる
pub fn claude_folder(path: &str) -> Result<&str, String> {
    let path = existing(path)?;
    // cmd は、ネットワークのフォルダでは始められず、黙って別のフォルダで始めてしまう
    if path.starts_with(r"\\") {
        return Err("ネットワーク上のフォルダでは、Claude Code を始められません".into());
    }
    Ok(path)
}

/// フォルダがあることを確かめる。ないまま開くと、エディタは空の画面を出し、理由がわからない
fn existing(path: &str) -> Result<&str, String> {
    Path::new(path)
        .is_dir()
        .then_some(path)
        .ok_or_else(|| format!("{path} が見つかりません"))
}

/// 起動する。終わるのは待たない。このアプリが終わっても、起動したものは残る
fn spawn(mut command: Command, flags: u32, name: &str) -> Result<(), String> {
    command
        .creation_flags(flags)
        .spawn()
        .map(drop)
        .map_err(|e| format!("{name} を起動できません（{e}）"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_missing_folders() {
        let gone = Location::Windows {
            path: r"C:\project-bridge-test\gone".into(),
        };
        for claude_in in ClaudeIn::ALL {
            assert!(open_claude(&gone, claude_in).unwrap_err().contains("gone"));
        }
    }

    #[test]
    fn keeps_settings_in_a_file() {
        let path =
            std::env::temp_dir().join(format!("project-bridge-launch-{}", std::process::id()));
        assert_eq!(load_from(&path), Ok(Settings::default()));
        let mut settings = Settings {
            claude_in: ClaudeIn::Desktop,
            editor: Some("Edit".into()),
            ..Settings::default()
        };
        settings.put_editor(Editor::new("Edit", "edit {path}", "").unwrap());
        save_to(&settings, &path).unwrap();
        assert_eq!(load_from(&path), Ok(settings));
        // 前の版で選んだエディタを引き継ぐ
        std::fs::write(
            &path,
            r#"{"version":1,"claude_in":"terminal","editor":"zed"}"#,
        )
        .unwrap();
        let old = load_from(&path).unwrap();
        assert_eq!(old.editors, Editor::presets());
        assert_eq!(old.editor.as_deref(), Some("Zed"));
        // 新しい版で書かれたものは、読み替えずに断る
        std::fs::write(
            &path,
            r#"{"version":99,"claude_in":"terminal","editor":null}"#,
        )
        .unwrap();
        assert!(load_from(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn keeps_the_chosen_editor_when_it_changes() {
        let mut settings = Settings {
            editor: Some("Zed".into()),
            ..Settings::default()
        };
        // 大文字と小文字だけが違う名前は、同じものとして置き換える
        settings.put_editor(Editor::new("ZED", "zed -n {path}", "").unwrap());
        assert_eq!(settings.editors.len(), 2);
        assert_eq!(settings.editor.as_deref(), Some("ZED"));
        settings.change_editor("VS Code", Editor::new("Code", "code {path}", "").unwrap());
        assert_eq!(settings.editor.as_deref(), Some("ZED"));
        assert_eq!(settings.missing_presets()[0].name, "VS Code");
        settings.remove_editor("zed");
        assert_eq!(settings.editors.len(), 1);
        assert_eq!(settings.editor, None);
        assert_eq!(settings.missing_presets().len(), 2);
    }
}
