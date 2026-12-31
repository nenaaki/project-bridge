//! git と wsl の呼び出しと、WSL のディストリビューションの状態。

use std::process::Output;

use crate::cli;

pub fn run(program: &str, args: &[&str]) -> Result<String, String> {
    succeeded(output(program, args)?)
}

/// CLI を呼ぶ（wsl.exe のメッセージも UTF-8 で受け取る）
pub fn output(program: &str, args: &[&str]) -> Result<Output, String> {
    let mut command = cli::command(program, args);
    // wsl.exe 自身のメッセージは、指定しないと UTF-16 で出る
    command.env("WSL_UTF8", "1");
    cli::output(command).map_err(|e| e.message(program))
}

/// 成功していれば標準出力を、失敗していればその理由を返す
pub fn succeeded(output: Output) -> Result<String, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return Ok(stdout.into_owned());
    }
    // wsl.exe はエラーを標準出力に出すことがある
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = [stderr.trim(), stdout.trim()]
        .into_iter()
        .find(|m| !m.is_empty())
        .unwrap_or("理由は不明です");
    Err(message.to_string())
}

/// ディストリビューションが動いているか（1 つも動いていないと wsl.exe は失敗を返す）
pub fn running(distro: &str) -> bool {
    run("wsl", &["--list", "--running", "--quiet"])
        .is_ok_and(|list| list.lines().any(|name| name.trim() == distro))
}
