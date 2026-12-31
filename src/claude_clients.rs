//! この PC の Claude Code（Windows と、WSL のディストリビューションごと）から使えるかを確かめる。
//!
//! それぞれの Claude Code に `claude mcp get` で尋ねる。Claude Code が中継コマンドを実際に起動して
//! 答えるので、登録の有無だけでなく、つながるかまでわかる。登録は変えない。

use std::path::PathBuf;

use crate::local_repos::Location;
use crate::{cli, gateway, local_repos};

/// Claude Code を動かす場所
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Windows,
    Wsl(String),
}

impl Place {
    /// 作業場所のあるところ
    pub fn of(location: &Location) -> Self {
        match location {
            Location::Windows { .. } => Self::Windows,
            Location::Wsl { distro, .. } => Self::Wsl(distro.clone()),
        }
    }

    /// 箱に出す短い名前
    pub fn name(&self) -> &str {
        match self {
            Self::Windows => "Windows",
            Self::Wsl(distro) => distro,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Windows => "Windows".into(),
            Self::Wsl(distro) => format!("WSL: {distro}"),
        }
    }
}

/// 確認の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientStatus {
    /// 使える。`other_relay` は、このアプリのものと違う中継コマンドが登録されているときの場所
    Connected {
        other_relay: Option<String>,
    },
    NotRegistered,
    /// 登録はあるが、つながらない（Claude Code の答え）
    NotConnected(String),
    CliNotFound,
    /// WSL が止まっているので、まだ見ていない
    WslStopped,
    Error(String),
}

impl ClientStatus {
    pub fn message(&self) -> String {
        match self {
            Self::Connected { other_relay: None } => "使えます".into(),
            Self::Connected {
                other_relay: Some(path),
            } => format!("使えます（このアプリとは別の場所の中継コマンド: {path}）"),
            Self::NotRegistered => {
                "登録されていません。登録コマンドをコピーして実行してください".into()
            }
            Self::NotConnected(status) => format!("登録はありますが、つながりません（{status}）"),
            Self::CliNotFound => "Claude Code が入っていません".into(),
            Self::WslStopped => {
                "WSL が止まっているので未確認です。「確かめる」を押すと起動して確かめます".into()
            }
            Self::Error(e) => format!("確認に失敗しました: {e}"),
        }
    }

    /// 箱に出す短い言い方
    pub fn short(&self) -> &'static str {
        match self {
            Self::Connected { .. } => "使える",
            Self::NotRegistered => "未登録",
            Self::NotConnected(_) => "つながらない",
            Self::CliNotFound => "Claude Code なし",
            Self::WslStopped => "未確認",
            Self::Error(_) => "確認失敗",
        }
    }

    /// 使えるか（None は、使えないとも言えない）
    pub fn is_ok(&self) -> Option<bool> {
        match self {
            Self::Connected { .. } => Some(true),
            Self::CliNotFound | Self::WslStopped => None,
            Self::NotRegistered | Self::NotConnected(_) | Self::Error(_) => Some(false),
        }
    }
}

/// 確かめる場所の一覧（UI スレッドでは呼ばない）。WSL が入っていなければ Windows だけ
pub fn places() -> Vec<Place> {
    let distros = local_repos::run("wsl", &["--list", "--quiet"]).unwrap_or_default();
    std::iter::once(Place::Windows)
        .chain(parse_distros(&distros))
        .collect()
}

fn parse_distros(list: &str) -> impl Iterator<Item = Place> {
    list.lines()
        .map(str::trim)
        // Docker Desktop が自分のために作るもので、利用者は中で作業しない
        .filter(|name| !name.is_empty() && !name.starts_with("docker-desktop"))
        .map(|name| Place::Wsl(name.to_string()))
}

/// WSL の中で動かすもの。
/// claude は利用者のシェルの設定で見つかる場所にあることが多いので、ログインシェルを通して呼ぶ。
/// `/mnt/` の下のものは Windows の claude なので、WSL に入っているとは数えない
const WSL_SCRIPT: &str = r#"s=${SHELL:-/bin/sh}
p=$("$s" -lic 'command -v claude' 2>/dev/null | tail -n 1)
case "$p" in ''|/mnt/*) exit 127;; esac
exec "$s" -lic 'claude mcp get project-bridge' 2>&1"#;

/// 使えるかを確かめる（UI スレッドでは呼ばない）。
/// `start_wsl` が false なら、止まっている WSL は起動せずに `WslStopped` を返す
pub fn check(place: &Place, start_wsl: bool) -> ClientStatus {
    // 開いているフォルダだけの登録を拾わないよう、ホームで尋ねる
    let output = match place {
        Place::Windows => {
            let mut command = cli::command("claude", &["mcp", "get", "project-bridge"]);
            if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
                command.current_dir(home);
            }
            match cli::output(command) {
                Err(cli::CliError::NotFound) => return ClientStatus::CliNotFound,
                other => other.map_err(|e| e.message("claude")),
            }
        }
        Place::Wsl(distro) => {
            if !start_wsl && !local_repos::wsl_running(distro) {
                return ClientStatus::WslStopped;
            }
            local_repos::output(
                "wsl",
                &["-d", distro, "--cd", "~", "--exec", "sh", "-c", WSL_SCRIPT],
            )
        }
    };
    let output = match output {
        Ok(output) => output,
        Err(e) => return ClientStatus::Error(e),
    };
    if output.status.code() == Some(127) {
        return ClientStatus::CliNotFound;
    }
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let relay = gateway::relay_for(matches!(place, Place::Wsl(_)));
    parse(&text, relay.as_deref().unwrap_or_default())
}

/// `claude mcp get` の答えを読む。`relay` は、このアプリの中継コマンドの場所
fn parse(text: &str, relay: &str) -> ClientStatus {
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.trim().strip_prefix(name))
            .map(str::trim)
    };
    if let Some(status) = field("Status:") {
        // 先頭の印（✔ など）は外して読む
        let status = status.trim_start_matches(|c: char| !c.is_alphanumeric());
        if status != "Connected" {
            return ClientStatus::NotConnected(status.to_string());
        }
        return ClientStatus::Connected {
            other_relay: field("Command:")
                .filter(|command| !command.eq_ignore_ascii_case(relay))
                .map(str::to_string),
        };
    }
    if text.contains("No MCP server") {
        return ClientStatus::NotRegistered;
    }
    let reason = text.lines().map(str::trim).rfind(|line| !line.is_empty());
    ClientStatus::Error(reason.unwrap_or("理由は不明です").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELAY: &str = r"C:\app\project-bridge-mcp.exe";

    fn answer(status: &str, command: &str) -> String {
        format!(
            "project-bridge:\n  Scope: User config (available in all your projects)\n  Status: {status}\n  Type: stdio\n  Command: {command}\n  Args:\n"
        )
    }

    #[test]
    fn reads_answers_of_claude() {
        let connected = parse(
            &answer("✔ Connected", r"c:\app\project-bridge-mcp.exe"),
            RELAY,
        );
        assert_eq!(connected, ClientStatus::Connected { other_relay: None });
        let other = parse(&answer("✔ Connected", r"C:\old\relay.exe"), RELAY);
        assert_eq!(
            other,
            ClientStatus::Connected {
                other_relay: Some(r"C:\old\relay.exe".into())
            }
        );
        assert_eq!(
            parse(&answer("✘ Failed to connect", RELAY), RELAY),
            ClientStatus::NotConnected("Failed to connect".into())
        );
        assert_eq!(
            parse(
                "No MCP server named \"project-bridge\". Configured servers: a, b",
                RELAY
            ),
            ClientStatus::NotRegistered
        );
        assert_eq!(
            parse("warn\nsomething broke\n\n", RELAY),
            ClientStatus::Error("something broke".into())
        );
    }

    #[test]
    fn lists_distros_without_docker() {
        let list = "Ubuntu\r\nDebian\r\ndocker-desktop\r\ndocker-desktop-data\r\n\r\n";
        assert_eq!(
            parse_distros(list).collect::<Vec<_>>(),
            [Place::Wsl("Ubuntu".into()), Place::Wsl("Debian".into())]
        );
    }

    /// 登録の有無は PC によって違うので、尋ねて答えを読めることだけを見る
    #[test]
    #[ignore = "WSL が要る"]
    fn asks_claude_in_wsl() {
        let place = places().into_iter().find(|p| *p != Place::Windows).unwrap();
        let status = check(&place, true);
        assert!(
            !matches!(status, ClientStatus::Error(_) | ClientStatus::WslStopped),
            "{status:?}"
        );
    }
}
