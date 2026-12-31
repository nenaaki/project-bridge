//! 外部の CLI（claude・gh・git・wsl）を、コンソール窓を出さずに呼ぶ。

use std::io;
use std::process::{Command, Output};

/// CLI を呼べなかった理由
#[derive(Debug)]
pub enum CliError {
    /// コマンドが見つからない
    NotFound,
    /// 起動できなかった
    Spawn(io::Error),
}

impl CliError {
    /// 画面に出す説明文
    pub fn message(&self, program: &str) -> String {
        match self {
            Self::NotFound => format!("{program} コマンドが見つかりません"),
            Self::Spawn(e) => format!("{program} を起動できません（{e}）"),
        }
    }
}

/// コンソール窓を出さない設定をする
fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// `program` を呼ぶ `Command` を作る。
///
/// まず実行ファイル（gh.exe など）として直接呼べるかを確かめ、
/// 見つからなければ `cmd /C` 経由で呼ぶ（npm で入れた claude.cmd などのため）。
pub fn command(program: &str, args: &[&str]) -> Command {
    let mut command = if which_exe(program) {
        let mut c = Command::new(program);
        c.args(args);
        c
    } else {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(program).args(args);
        c
    };
    hide_window(&mut command);
    command
}

/// PATH 上に `program.exe` があるか
fn which_exe(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(format!("{program}.exe")).is_file())
}

/// 呼んで、終わるまで待つ
pub fn run(program: &str, args: &[&str]) -> Result<Output, CliError> {
    output(command(program, args))
}

/// 作った `Command` を呼んで、終わるまで待つ
pub fn output(mut command: Command) -> Result<Output, CliError> {
    let output = command.output().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            CliError::NotFound
        } else {
            CliError::Spawn(e)
        }
    })?;
    // cmd はコマンドが見つからないと 9009 を返す
    if output.status.code() == Some(9009) {
        return Err(CliError::NotFound);
    }
    Ok(output)
}
