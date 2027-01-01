//! 作業場所で、Claude Code とエディタを起動する。
//!
//! 起動するのは、利用者がボタンを押したときだけ。指示文は渡さず、起動したあとのことには関わらない。

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::local::Location;
use crate::store;

/// 保存ファイルの形の版（形を変えたら上げて、読むときに移し替える）
const FILE_VERSION: u32 = 1;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Editor {
    VsCode,
    Zed,
}

/// 起動の設定
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    pub claude_in: ClaudeIn,
    /// None なら、この PC にある最初のもの
    pub editor: Option<Editor>,
}

/// 保存ファイルの中身
#[derive(Serialize, Deserialize)]
struct SettingsFile {
    version: u32,
    claude_in: ClaudeIn,
    editor: Option<Editor>,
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
    Ok(Settings {
        claude_in: file.claude_in,
        editor: file.editor,
    })
}

fn save_to(settings: &Settings, path: &Path) -> Result<(), String> {
    let file = SettingsFile {
        version: FILE_VERSION,
        claude_in: settings.claude_in,
        editor: settings.editor,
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
        Location::Windows { path } => existing(path)?,
    };
    // cmd は、ネットワークのフォルダでは始められず、黙って別のフォルダで始めてしまう
    if path.starts_with(r"\\") {
        return Err("ネットワーク上のフォルダでは、Claude Code を始められません".into());
    }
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

impl Editor {
    pub const ALL: [Self; 2] = [Self::VsCode, Self::Zed];

    pub fn name(self) -> &'static str {
        match self {
            Self::VsCode => "VS Code",
            Self::Zed => "Zed",
        }
    }

    /// この PC にある本体。入れ方によって PATH にないことがあるので、いつもの場所も見る
    pub fn find(self) -> Option<PathBuf> {
        let folders = std::env::var_os("PATH").unwrap_or_default();
        let on_path = std::env::split_paths(&folders).filter_map(|dir| match self {
            // code.cmd はバッチファイルで、フォルダ名の記号を正しく渡せないので、本体を直接呼ぶ
            Self::VsCode => dir
                .join("code.cmd")
                .is_file()
                .then(|| dir.parent().map(|parent| parent.join("Code.exe")))?,
            Self::Zed => Some(dir.join("zed.exe")),
        });
        let usual = ["LOCALAPPDATA", "ProgramFiles"]
            .into_iter()
            .filter_map(|name| {
                let base = PathBuf::from(std::env::var_os(name)?);
                Some(match (self, name) {
                    (Self::VsCode, "LOCALAPPDATA") => {
                        base.join(r"Programs\Microsoft VS Code\Code.exe")
                    }
                    (Self::VsCode, _) => base.join(r"Microsoft VS Code\Code.exe"),
                    (Self::Zed, "LOCALAPPDATA") => base.join(r"Programs\Zed\bin\zed.exe"),
                    (Self::Zed, _) => base.join(r"Zed\bin\zed.exe"),
                })
            });
        on_path.chain(usual).find(|path| path.is_file())
    }

    /// WSL の場所は、エディタの WSL 用の開き方で開く
    fn args(self, location: &Location) -> Vec<String> {
        match (self, location) {
            (_, Location::Windows { path }) => vec![path.clone()],
            (Self::VsCode, Location::Wsl { distro, path }) => {
                vec!["--remote".into(), format!("wsl+{distro}"), path.clone()]
            }
            (Self::Zed, Location::Wsl { distro, path }) => {
                vec!["--wsl".into(), distro.clone(), path.clone()]
            }
        }
    }

    /// 作業場所を開く（UI スレッドでは呼ばない）
    pub fn open(self, location: &Location) -> Result<(), String> {
        if let Location::Windows { path } = location {
            existing(path)?;
        }
        let name = self.name();
        let program = self
            .find()
            .ok_or_else(|| format!("{name} が見つかりません"))?;
        let mut command = Command::new(program);
        command.args(self.args(location));
        spawn(command, CREATE_NO_WINDOW, name)
    }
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
    fn opens_wsl_folders_inside_the_distribution() {
        let windows = Location::Windows {
            path: r"C:\work\a & b".into(),
        };
        let wsl = Location::Wsl {
            distro: "Ubuntu".into(),
            path: "/home/user/my repo".into(),
        };
        for editor in Editor::ALL {
            assert_eq!(editor.args(&windows), [r"C:\work\a & b"]);
        }
        assert_eq!(
            Editor::VsCode.args(&wsl),
            ["--remote", "wsl+Ubuntu", "/home/user/my repo"]
        );
        assert_eq!(
            Editor::Zed.args(&wsl),
            ["--wsl", "Ubuntu", "/home/user/my repo"]
        );
    }

    #[test]
    fn refuses_missing_folders() {
        let gone = Location::Windows {
            path: r"C:\project-bridge-test\gone".into(),
        };
        for claude_in in ClaudeIn::ALL {
            assert!(open_claude(&gone, claude_in).unwrap_err().contains("gone"));
        }
        assert!(Editor::VsCode.open(&gone).unwrap_err().contains("gone"));
    }

    #[test]
    fn keeps_settings_in_a_file() {
        let path =
            std::env::temp_dir().join(format!("project-bridge-launch-{}", std::process::id()));
        assert_eq!(load_from(&path), Ok(Settings::default()));
        let settings = Settings {
            claude_in: ClaudeIn::Desktop,
            editor: Some(Editor::Zed),
        };
        save_to(&settings, &path).unwrap();
        assert_eq!(load_from(&path), Ok(settings));
        // 新しい版で書かれたものは、読み替えずに断る
        std::fs::write(
            &path,
            r#"{"version":99,"claude_in":"terminal","editor":null}"#,
        )
        .unwrap();
        assert!(load_from(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
