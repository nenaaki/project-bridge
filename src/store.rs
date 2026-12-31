//! 秘密情報でない設定を `%APPDATA%\project-bridge\` のファイルに読み書きする共通処理。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// `%APPDATA%\project-bridge\<file_name>`
pub fn path(file_name: &str) -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA").ok_or("APPDATA が設定されていません")?;
    Ok(PathBuf::from(appdata)
        .join("project-bridge")
        .join(file_name))
}

/// ファイルを読む（なければ None）
fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// ファイルに書く。書きかけで壊れないよう、別のファイルに書いてから置き換える
fn write(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

/// JSON のファイルを読む（なければ None）。`what` はエラー文に出す、中身の名前
pub fn read_json<T: DeserializeOwned>(path: &Path, what: &str) -> Result<Option<T>, String> {
    let text = read(path).map_err(|e| format!("{what}を読めません（{e}）"))?;
    text.map(|text| serde_json::from_str(&text))
        .transpose()
        .map_err(|e| format!("{what}のファイルが壊れています（{e}）"))
}

/// このアプリが読める版（`latest` まで）のファイルかを確かめる
pub fn check_version(version: u32, latest: u32, what: &str) -> Result<(), String> {
    if version > latest {
        return Err(format!(
            "{what}のファイルが新しい版（{version}）で書かれています。アプリを更新してください"
        ));
    }
    Ok(())
}

/// JSON のファイルに書く
pub fn write_json(path: &Path, what: &str, value: &impl Serialize) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    write(path, &json).map_err(|e| format!("{what}を保存できません（{e}）"))
}
