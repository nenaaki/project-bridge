//! 中継コマンド（`project-bridge-mcp`）の場所と、Claude Code への登録コマンド。

use std::path::PathBuf;

/// 中継コマンドの場所（アプリと同じフォルダに置く）
fn relay_path() -> Result<PathBuf, String> {
    let app = std::env::current_exe().map_err(|e| e.to_string())?;
    let relay = app.with_file_name("project-bridge-mcp.exe");
    if relay.is_file() {
        Ok(relay)
    } else {
        Err(format!("{} が見つかりません", relay.display()))
    }
}

/// Claude Code に登録する中継コマンドの場所。`wsl` が true なら、WSL の中から見た場所
pub fn relay_for(wsl: bool) -> Result<String, String> {
    let relay = relay_path()?.to_string_lossy().into_owned();
    if wsl {
        wsl_path(&relay).ok_or_else(|| "WSL から見える場所にアプリがありません".into())
    } else {
        Ok(relay)
    }
}

/// Claude Code に登録するコマンド。`wsl` が true なら、WSL の中の Claude Code 用
pub fn register_command(wsl: bool) -> Result<String, String> {
    let path = relay_for(wsl)?;
    Ok(format!(
        "claude mcp add --scope user project-bridge -- '{}'",
        // PowerShell と sh で、' の中の ' の書き方が違う
        path.replace('\'', if wsl { r"'\''" } else { "''" })
    ))
}

/// `C:\app\x.exe` を `/mnt/c/app/x.exe` にする
fn wsl_path(path: &str) -> Option<String> {
    let (drive, rest) = path.split_once(":\\")?;
    (drive.len() == 1).then(|| {
        format!(
            "/mnt/{}/{}",
            drive.to_ascii_lowercase(),
            rest.replace('\\', "/")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_path_for_wsl() {
        assert_eq!(
            wsl_path(r"C:\my app\x.exe").as_deref(),
            Some("/mnt/c/my app/x.exe")
        );
        assert_eq!(wsl_path(r"\\server\share\x.exe"), None);
    }
}
