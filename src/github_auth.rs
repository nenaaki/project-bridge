//! GitHub にアクセスできるかを、GitHub CLI（gh）のログイン状態で確かめる。
//!
//! トークンは gh が自分で Windows の資格情報マネージャーに保存するので、このアプリでは持たない。
//! ログインは `gh auth login --web`（デバイスフロー）で行い、ブラウザは標準ブラウザを開く。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use serde::Deserialize;

use crate::cli::{self, CliError};

const HOST: &str = "github.com";

/// 確認の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GithubStatus {
    /// アクセスできる
    LoggedIn { login: String },
    /// ログインしていない
    NotLoggedIn,
    /// ログインはしているが、トークンが使えない（失効など）
    Invalid { login: String },
    /// gh コマンドが見つからない
    CliNotFound,
    /// 確認に失敗した
    Error(String),
}

impl GithubStatus {
    /// 画面に出す説明文
    pub fn message(&self) -> String {
        match self {
            Self::LoggedIn { login } => format!("GitHub にアクセスできます（{login}）"),
            Self::NotLoggedIn => "GitHub にログインしていません".into(),
            Self::Invalid { login } => {
                format!("GitHub のトークン（{login}）が使えません。ログインし直してください")
            }
            Self::CliNotFound => {
                "GitHub CLI（gh コマンド）が見つかりません。インストールしてください".into()
            }
            Self::Error(e) => format!("GitHub の確認に失敗しました: {e}"),
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Self::LoggedIn { .. })
    }

    /// ブラウザでログインし直せる状態か
    pub fn can_login(&self) -> bool {
        matches!(
            self,
            Self::NotLoggedIn | Self::Invalid { .. } | Self::Error(_)
        )
    }
}

/// `gh auth status --json hosts` の出力
#[derive(Debug, Deserialize)]
struct RawStatus {
    #[serde(default)]
    hosts: HashMap<String, Vec<RawAccount>>,
}

#[derive(Debug, Deserialize)]
struct RawAccount {
    #[serde(default)]
    state: String,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    login: String,
}

/// `gh auth status --json hosts` の出力を読んで判定する
pub fn parse_status(json: &str) -> GithubStatus {
    let raw: RawStatus = match serde_json::from_str(json) {
        Ok(raw) => raw,
        Err(e) => return GithubStatus::Error(format!("出力を読めません（{e}）")),
    };
    let Some(account) = raw
        .hosts
        .get(HOST)
        .and_then(|accounts| accounts.iter().find(|a| a.active))
    else {
        return GithubStatus::NotLoggedIn;
    };
    if account.state == "success" {
        GithubStatus::LoggedIn {
            login: account.login.clone(),
        }
    } else {
        GithubStatus::Invalid {
            login: account.login.clone(),
        }
    }
}

/// gh を呼んで確かめる（UI スレッドでは呼ばない）
pub fn check() -> GithubStatus {
    // --json を付けると、ログインしていなくても終了コード 0 で JSON を返す
    let output = match cli::run(
        "gh",
        &["auth", "status", "--hostname", HOST, "--json", "hosts"],
    ) {
        Ok(output) => output,
        Err(CliError::NotFound) => return GithubStatus::CliNotFound,
        Err(CliError::Spawn(e)) => return GithubStatus::Error(format!("起動できません（{e}）")),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !stdout.trim().is_empty() {
        return parse_status(&stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    GithubStatus::Error(format!(
        "終了コード {:?}: {}",
        output.status.code(),
        stderr.trim()
    ))
}

/// リポジトリに対する自分の権限
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Admin,
    Maintain,
    Write,
    Triage,
    Read,
}

impl Permission {
    /// 画面に出す名前
    pub fn label(self) -> &'static str {
        match self {
            Self::Admin => "管理者",
            Self::Maintain => "メンテナー",
            Self::Write => "書き込み",
            Self::Triage => "トリアージ",
            Self::Read => "読み取り",
        }
    }
}

/// アクセスできるリポジトリ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    /// GitHub のリポジトリ ID（名前を変えても変わらない）
    pub id: u64,
    /// `owner/name`
    pub full_name: String,
    pub private: bool,
    /// 組織のリポジトリか（false なら個人のもの）
    pub in_org: bool,
    pub permission: Permission,
    pub description: Option<String>,
    /// ブラウザで開く URL
    pub url: String,
}

/// `GET /user/repos` の応答のうち、使う項目だけ
#[derive(Debug, Deserialize)]
struct RawRepo {
    id: u64,
    full_name: String,
    #[serde(default)]
    private: bool,
    html_url: String,
    #[serde(default)]
    description: Option<String>,
    owner: RawOwner,
    #[serde(default)]
    permissions: RawPermissions,
}

#[derive(Debug, Deserialize)]
struct RawOwner {
    #[serde(rename = "type", default)]
    kind: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawPermissions {
    admin: bool,
    maintain: bool,
    push: bool,
    triage: bool,
}

impl From<RawRepo> for Repo {
    fn from(raw: RawRepo) -> Self {
        let p = &raw.permissions;
        let permission = if p.admin {
            Permission::Admin
        } else if p.maintain {
            Permission::Maintain
        } else if p.push {
            Permission::Write
        } else if p.triage {
            Permission::Triage
        } else {
            Permission::Read
        };
        Self {
            id: raw.id,
            full_name: raw.full_name,
            private: raw.private,
            in_org: raw.owner.kind == "Organization",
            permission,
            description: raw.description.filter(|d| !d.trim().is_empty()),
            url: raw.html_url,
        }
    }
}

/// `gh api --paginate` の出力（ページごとの配列が続けて並ぶ）を読む
pub fn parse_repos(output: &str) -> Result<Vec<Repo>, String> {
    let mut repos = Vec::new();
    for page in serde_json::Deserializer::from_str(output).into_iter::<Vec<RawRepo>>() {
        let page = page.map_err(|e| format!("一覧を読めません（{e}）"))?;
        repos.extend(page.into_iter().map(Repo::from));
    }
    Ok(repos)
}

/// 自分がアクセスできるリポジトリ（自分のもの・コラボレーター・所属組織のもの）を、
/// 最近 push された順に取る（UI スレッドでは呼ばない）
pub fn list_repos() -> Result<Vec<Repo>, String> {
    // クエリは -f で渡す（GET なので URL のクエリになる。& を引数に書かずに済む）
    let output = match cli::run(
        "gh",
        &[
            "api",
            "--method",
            "GET",
            "--paginate",
            "user/repos",
            "-f",
            "per_page=100",
            "-f",
            "affiliation=owner,collaborator,organization_member",
            "-f",
            "sort=pushed",
        ],
    ) {
        Ok(output) => output,
        Err(CliError::NotFound) => return Err("gh コマンドが見つかりません".into()),
        Err(CliError::Spawn(e)) => return Err(format!("gh を起動できません（{e}）")),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("一覧を取れませんでした: {}", stderr.trim()));
    }
    parse_repos(&String::from_utf8_lossy(&output.stdout))
}

/// 進行中のブラウザログイン
pub struct LoginSession {
    child: Child,
    lines: Receiver<String>,
    /// ブラウザで入力するワンタイムコード
    pub code: String,
    /// 開くページ（https://github.com/login/device）
    pub url: String,
}

impl LoginSession {
    /// ブラウザでの認証が終わるまで待つ
    pub fn wait(mut self) -> Result<(), String> {
        let status = self.child.wait().map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            let rest: Vec<String> = self.lines.try_iter().collect();
            Err(format!(
                "gh auth login が失敗しました（終了コード {:?}）: {}",
                status.code(),
                rest.join(" ")
            ))
        }
    }
}

/// `gh auth login --web` を始めて、ワンタイムコードと URL が出るまで待つ（UI スレッドでは呼ばない）。
///
/// gh はターミナルにつながっていないとブラウザを開かないので、URL はアプリ側で標準ブラウザに渡す。
pub fn start_login() -> Result<LoginSession, String> {
    let mut child = cli::command(
        "gh",
        &[
            "auth",
            "login",
            "--web",
            "--clipboard",
            "--hostname",
            HOST,
            "--git-protocol",
            "https",
            "--skip-ssh-key",
        ],
    )
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .map_err(|e| format!("gh を起動できません（{e}）"))?;

    // stdout と stderr を行ごとに受け取る（どちらに出るかは gh 次第なので両方読む）
    let (tx, rx) = mpsc::channel();
    for stream in [
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let tx = tx.clone();
        thread::spawn(move || {
            // 受け手がいなくなっても、gh が詰まらないように最後まで読み切る
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
    }
    drop(tx);

    let mut code = None;
    let mut url = None;
    let mut seen = Vec::new();
    while code.is_none() || url.is_none() {
        let Ok(line) = rx.recv() else {
            // 出力が終わった＝gh が終わった
            let _ = child.wait();
            return Err(format!(
                "ワンタイムコードを受け取れませんでした: {}",
                seen.join(" ")
            ));
        };
        code = code.or_else(|| find_code(&line));
        url = url.or_else(|| find_url(&line));
        seen.push(line);
    }

    Ok(LoginSession {
        child,
        lines: rx,
        code: code.unwrap_or_default(),
        url: url.unwrap_or_default(),
    })
}

/// `XXXX-XXXX` 形式のワンタイムコードを探す
fn find_code(line: &str) -> Option<String> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .find(|word| {
            let b = word.as_bytes();
            b.len() == 9
                && b[4] == b'-'
                && b[..4].iter().chain(&b[5..]).all(u8::is_ascii_alphanumeric)
        })
        .map(str::to_string)
}

/// GitHub の https URL を探す（それ以外の URL はブラウザに渡さない）
fn find_url(line: &str) -> Option<String> {
    line.split_whitespace()
        .find(|word| word.starts_with("https://github.com/"))
        .map(|word| word.trim_end_matches(['.', ',', ')']).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_paginated_repos() {
        // --paginate はページごとの配列を続けて出す
        let output = r#"[{"id":1,"full_name":"me/tool","private":false,"html_url":"https://github.com/me/tool","description":"便利ツール","owner":{"type":"User"},"permissions":{"admin":true,"maintain":true,"push":true,"triage":true,"pull":true}}]
[{"id":2,"full_name":"corp/app","private":true,"html_url":"https://github.com/corp/app","description":"","owner":{"type":"Organization"},"permissions":{"admin":false,"maintain":false,"push":false,"triage":false,"pull":true}}]"#;
        let repos = parse_repos(output).unwrap();
        assert_eq!(repos.len(), 2);
        assert_eq!(repos[0].full_name, "me/tool");
        assert_eq!((repos[0].id, repos[1].id), (1, 2));
        assert_eq!(repos[0].permission, Permission::Admin);
        assert!(!repos[0].in_org);
        assert_eq!(repos[1].permission, Permission::Read);
        assert!(repos[1].private && repos[1].in_org);
        assert_eq!(repos[1].description, None);
    }

    #[test]
    fn parses_empty_list() {
        assert_eq!(parse_repos("[]").unwrap(), Vec::new());
    }

    #[test]
    fn logged_in() {
        let json = r#"{"hosts":{"github.com":[{"state":"success","active":true,"host":"github.com","login":"octocat","tokenSource":"keyring"}]}}"#;
        assert_eq!(
            parse_status(json),
            GithubStatus::LoggedIn {
                login: "octocat".into()
            }
        );
    }

    #[test]
    fn not_logged_in() {
        assert_eq!(parse_status(r#"{"hosts":{}}"#), GithubStatus::NotLoggedIn);
    }

    #[test]
    fn invalid_token() {
        let json =
            r#"{"hosts":{"github.com":[{"state":"error","active":true,"login":"octocat"}]}}"#;
        assert_eq!(
            parse_status(json),
            GithubStatus::Invalid {
                login: "octocat".into()
            }
        );
    }

    #[test]
    fn finds_code_and_url() {
        assert_eq!(
            find_code("! One-time code (4980-F957) copied to clipboard").as_deref(),
            Some("4980-F957")
        );
        assert_eq!(
            find_url(
                "Open this URL to continue in your web browser: https://github.com/login/device"
            )
            .as_deref(),
            Some("https://github.com/login/device")
        );
        assert_eq!(find_url("see https://example.com/"), None);
    }
}
