//! 作業場所を開くエディタ。名前と、Windows 用・WSL 用のコマンドで登録する。
//!
//! コマンドはシェルを通さない。引数に分けてから場所を入れるので、フォルダ名に空白や記号があっても、
//! 引数の数は変わらない。

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::{CREATE_NO_WINDOW, existing, spawn};
use crate::local::Location;

/// 作業場所のパスに置き換わるもの
const PATH: &str = "{path}";
/// WSL のディストリビューションの名前に置き換わるもの
const DISTRO: &str = "{distro}";

/// 名前の長さの上限（作業場所の箱のボタンに収まる長さ）
const NAME_MAX: usize = 20;
/// コマンドの長さの上限（承認の画面で、全体を読める長さ）
const COMMAND_MAX: usize = 400;

/// 登録したエディタ。コマンドがない側の作業場所では使えない
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Editor {
    pub name: String,
    pub windows: Option<String>,
    pub wsl: Option<String>,
}

impl Editor {
    /// 入力したものを確かめて作る。空のコマンドは、なしとして扱う
    pub fn new(name: &str, windows: &str, wsl: &str) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("エディタの名前を入れてください".into());
        }
        if name.chars().count() > NAME_MAX {
            return Err(format!("エディタの名前は {NAME_MAX} 文字までです"));
        }
        if name.contains(is_hidden) {
            return Err("エディタの名前に、画面に出ない文字が入っています".into());
        }
        let command = |label: &str, command: &str, distro: bool| {
            let command = command.trim();
            if command.is_empty() {
                return Ok(None);
            }
            check_command(command, distro).map_err(|e| format!("{label}用のコマンド: {e}"))?;
            Ok::<_, String>(Some(command.to_string()))
        };
        let editor = Self {
            name: name.into(),
            windows: command("Windows ", windows, false)?,
            wsl: command("WSL ", wsl, true)?,
        };
        if editor.windows.is_none() && editor.wsl.is_none() {
            return Err("Windows 用か WSL 用のコマンドを入れてください".into());
        }
        Ok(editor)
    }

    /// 最初から登録してあるもの
    pub fn presets() -> Vec<Self> {
        let preset = |name: &str, windows: &str, wsl: &str| Self {
            name: name.into(),
            windows: Some(windows.into()),
            wsl: Some(wsl.into()),
        };
        vec![
            preset(
                "VS Code",
                "code {path}",
                "code --remote wsl+{distro} {path}",
            ),
            preset("Zed", "zed {path}", "zed --wsl {distro} {path}"),
        ]
    }

    /// 同じ名前か（大文字と小文字は区別しない）
    pub fn is_named(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.to_lowercase()
    }

    /// 画面や返事に出す、使える側の名前とコマンド
    pub fn commands(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [("Windows", &self.windows), ("WSL", &self.wsl)]
            .into_iter()
            .filter_map(|(label, command)| Some((label, command.as_deref()?)))
    }

    /// その場所を開くコマンド
    pub fn command_for(&self, location: &Location) -> Option<&str> {
        match location {
            Location::Windows { .. } => self.windows.as_deref(),
            Location::Wsl { .. } => self.wsl.as_deref(),
        }
    }

    /// 作業場所を開く（UI スレッドでは呼ばない）
    pub fn open(&self, location: &Location) -> Result<(), String> {
        if let Location::Windows { path } = location {
            existing(path)?;
        }
        let name = &self.name;
        let template = self
            .command_for(location)
            .ok_or_else(|| format!("{name} には、この場所を開くコマンドがありません"))?;
        let (program, args) = command_line(template, location)?;
        let found =
            find_program(&program).ok_or_else(|| format!("{name}（{program}）が見つかりません"))?;
        let mut command = Command::new(found);
        command.args(args);
        spawn(command, CREATE_NO_WINDOW, name)
    }
}

/// 画面に出ない文字と、並びを入れ替える文字。承認の画面で、コマンドを違うものに見せられる
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}')
}

fn check_command(command: &str, distro: bool) -> Result<(), String> {
    if command.chars().count() > COMMAND_MAX {
        return Err(format!("{COMMAND_MAX} 文字までです"));
    }
    if command.contains(is_hidden) {
        return Err("画面に出ない文字が入っています".into());
    }
    let words = split(command)?;
    let (program, args) = words.split_first().ok_or("コマンドがありません")?;
    if program.contains(PATH) || program.contains(DISTRO) {
        return Err("動かすプログラムに、場所は使えません".into());
    }
    if program.contains(['\\', '/']) && !Path::new(program).is_absolute() {
        return Err("プログラムは、名前だけか、ドライブからのパスで書いてください".into());
    }
    if !args.iter().any(|arg| arg.contains(PATH)) {
        return Err(format!("開く場所を示す {PATH} を引数に入れてください"));
    }
    if !distro && args.iter().any(|arg| arg.contains(DISTRO)) {
        return Err(format!("{DISTRO} は WSL 用のコマンドでだけ使えます"));
    }
    Ok(())
}

/// 空白で分ける。`"` で囲んだところは分けない（`\` はパスの区切りなので、特別に扱わない）
fn split(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    for c in command.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            c if c.is_whitespace() && !quoted => words.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    if quoted {
        return Err("\" が閉じていません".into());
    }
    words.extend(word);
    Ok(words)
}

/// 動かすプログラムと、場所を入れた引数
fn command_line(template: &str, location: &Location) -> Result<(String, Vec<String>), String> {
    let (path, distro) = match location {
        Location::Windows { path } => (path, None),
        Location::Wsl { distro, path } => (path, Some(distro)),
    };
    let mut words = split(template)?.into_iter();
    let program = words.next().ok_or("コマンドがありません")?;
    let args = words.map(|word| {
        // パスのほうをあとに入れる（パスの中の {distro} を置き換えないように）
        let word = match distro {
            Some(distro) => word.replace(DISTRO, distro),
            None => word,
        };
        word.replace(PATH, path)
    });
    Ok((program, args.collect()))
}

/// コマンドのプログラムが、この PC にあるか
pub fn is_installed(command: &str) -> bool {
    split(command)
        .ok()
        .and_then(|words| find_program(words.first()?))
        .is_some()
}

/// プログラムの本体。名前だけなら PATH から探す
fn find_program(program: &str) -> Option<PathBuf> {
    let path = Path::new(program);
    if path.is_absolute() {
        return executables(path).find(|path| is_program(path));
    }
    if program.contains(['\\', '/']) {
        return None;
    }
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let on_path = std::env::split_paths(&folders)
        // いまのフォルダにあるものを、うっかり動かさない
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| executables(&dir.join(program)).collect::<Vec<_>>())
        .find(|path| is_program(path));
    on_path
        .map(|path| vs_code_itself(&path).unwrap_or(path))
        .or_else(|| usual_places(program).into_iter().find(|p| is_program(p)))
}

/// 拡張子を省いたときに探すもの
fn executables(path: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let known = |e: &OsStr| {
        ["exe", "cmd", "bat"]
            .iter()
            .any(|k| e.eq_ignore_ascii_case(k))
    };
    let extensions: &[&str] = if path.extension().is_some_and(known) {
        &[""]
    } else {
        &[".exe", ".cmd", ".bat"]
    };
    let path = path.as_os_str().to_owned();
    extensions.iter().map(move |extension| {
        let mut path = path.clone();
        path.push(extension);
        path.into()
    })
}

/// ストアのアプリ（`wt.exe` など）の入口は、ふつうのファイルとしては調べられない
fn is_program(path: &Path) -> bool {
    path.is_file() || path.symlink_metadata().is_ok_and(|meta| !meta.is_dir())
}

/// `code` はバッチファイルで、フォルダ名の記号を渡せないことがあるので、本体を直接呼ぶ
fn vs_code_itself(path: &Path) -> Option<PathBuf> {
    if !path.file_name()?.eq_ignore_ascii_case("code.cmd") {
        return None;
    }
    let app = path.parent()?.parent()?.join("Code.exe");
    app.is_file().then_some(app)
}

/// 入れ方によって PATH にないことがあるものの、いつもの場所
fn usual_places(program: &str) -> Vec<PathBuf> {
    let (local, all) = match program.to_ascii_lowercase().as_str() {
        "code" => (
            r"Programs\Microsoft VS Code\Code.exe",
            r"Microsoft VS Code\Code.exe",
        ),
        "zed" => (r"Programs\Zed\bin\zed.exe", r"Zed\bin\zed.exe"),
        _ => return Vec::new(),
    };
    [("LOCALAPPDATA", local), ("ProgramFiles", all)]
        .into_iter()
        .filter_map(|(base, place)| Some(PathBuf::from(std::env::var_os(base)?).join(place)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows(path: &str) -> Location {
        Location::Windows { path: path.into() }
    }

    fn wsl(path: &str) -> Location {
        Location::Wsl {
            distro: "Ubuntu".into(),
            path: path.into(),
        }
    }

    #[test]
    fn fills_in_the_location_after_splitting() {
        let args = |command: &str, location| command_line(command, &location).unwrap().1;
        for editor in Editor::presets() {
            let command = editor.windows.unwrap();
            assert_eq!(
                args(&command, windows(r"C:\work\a & b")),
                [r"C:\work\a & b"]
            );
        }
        let presets = Editor::presets().into_iter().map(|e| e.wsl.unwrap());
        let filled: Vec<_> = presets
            .map(|c| args(&c, wsl("/home/user/my repo")))
            .collect();
        assert_eq!(filled[0], ["--remote", "wsl+Ubuntu", "/home/user/my repo"]);
        assert_eq!(filled[1], ["--wsl", "Ubuntu", "/home/user/my repo"]);
        // 場所の中の記号は、引数を増やさず、もう一度置き換えられもしない
        assert_eq!(
            args("x --dir={path}", wsl(r#"/a" --run {distro}"#)),
            [r#"--dir=/a" --run {distro}"#]
        );
        let (program, _) =
            command_line(r#""C:\Program Files\My Editor\edit.exe" {path}"#, &wsl("/")).unwrap();
        assert_eq!(program, r"C:\Program Files\My Editor\edit.exe");
    }

    #[test]
    fn checks_what_is_registered() {
        let ok = Editor::new(" Edit ", "edit {path}", " ").unwrap();
        assert_eq!((ok.name.as_str(), ok.wsl), ("Edit", None));
        for editor in Editor::presets() {
            let (windows, wsl) = (editor.windows.clone().unwrap(), editor.wsl.clone().unwrap());
            assert_eq!(Editor::new(&editor.name, &windows, &wsl), Ok(editor));
        }
        for (name, windows, wsl) in [
            ("", "edit {path}", ""),
            ("Edit", "", ""),
            ("Edit", "edit", ""),
            ("Edit", "{path} {path}", ""),
            ("Edit", "edit {distro} {path}", ""),
            ("Edit", "", r#"edit "{path}"#),
            ("Edit", r"tools\edit.exe {path}", ""),
            ("Edit", "edit {path}\nother", ""),
            ("Edit", "edit \u{202e}{path}", ""),
            ("Edit\u{200b}", "edit {path}", ""),
            (
                "とても長い名前のエディタを登録しようとしている",
                "edit {path}",
                "",
            ),
        ] {
            assert!(
                Editor::new(name, windows, wsl).is_err(),
                "{name} {windows} {wsl}"
            );
        }
    }

    #[test]
    fn finds_programs() {
        assert!(is_installed("cmd {path}"));
        assert!(is_installed("CMD.EXE {path}"));
        assert!(is_installed(r"C:\Windows\System32\cmd {path}"));
        assert!(!is_installed("project-bridge-test-gone {path}"));
        assert!(!is_installed(r".\cmd.exe {path}"));
    }

    #[test]
    fn refuses_what_it_cannot_open() {
        let editor = Editor::new("Edit", "project-bridge-test-gone {path}", "").unwrap();
        let gone = editor.open(&windows(r"C:\project-bridge-test\gone"));
        assert!(gone.unwrap_err().contains(r"test\gone"));
        let missing = editor.open(&windows(r"C:\"));
        assert!(missing.unwrap_err().contains("project-bridge-test-gone"));
        assert!(editor.open(&wsl("/")).is_err());
    }
}
