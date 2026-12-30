//! 秘密情報でない設定を `%APPDATA%\project-bridge\` のファイルに読み書きする共通処理。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `%APPDATA%\project-bridge\<file_name>`
pub fn path(file_name: &str) -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA").ok_or("APPDATA が設定されていません")?;
    Ok(PathBuf::from(appdata)
        .join("project-bridge")
        .join(file_name))
}

/// ファイルを読む（なければ None）
pub fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// ファイルに書く。書きかけで壊れないよう、別のファイルに書いてから置き換える
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}
