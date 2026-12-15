//! Claude のサブスクリプション（claude.ai のログイン）を使えるかを確かめる。
//!
//! Claude Code の CLI（`claude auth status --json`）に問い合わせて、その結果を読む。
//! API キーや Bedrock・Vertex などで認証している場合は「サブスクではない」とみなす。

use serde::Deserialize;

use crate::cli::{self, CliError};

/// 確認の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStatus {
    /// サブスクを使える（`plan` は Pro・Max・Team などのプラン名。CLI が返さないときは None）
    Subscription { plan: Option<String> },
    /// ログインはしているが、サブスクではない方法で認証している
    NotSubscription { method: String },
    /// ログインしていない
    NotLoggedIn,
    /// `claude` コマンドが見つからない
    CliNotFound,
    /// 確認に失敗した
    Error(String),
}

impl AuthStatus {
    /// 画面に出す説明文
    pub fn message(&self) -> String {
        match self {
            Self::Subscription { plan: Some(plan) } => {
                format!("Claude のサブスクを使えます（プラン: {plan}）")
            }
            Self::Subscription { plan: None } => "Claude のサブスクを使えます".into(),
            Self::NotSubscription { method } => {
                format!(
                    "サブスクではなく {method} で認証しています。`claude /login` で claude.ai のアカウントにログインしてください"
                )
            }
            Self::NotLoggedIn => {
                "Claude にログインしていません。`claude /login` でログインしてください".into()
            }
            Self::CliNotFound => {
                "Claude Code（claude コマンド）が見つかりません。インストールしてください".into()
            }
            Self::Error(e) => format!("確認に失敗しました: {e}"),
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Subscription { .. })
    }
}

/// `claude auth status --json` の出力のうち、使う項目だけ
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStatus {
    #[serde(default)]
    logged_in: bool,
    #[serde(default)]
    auth_method: Option<String>,
    #[serde(default)]
    api_provider: Option<String>,
    #[serde(default)]
    api_key_source: Option<String>,
    #[serde(default)]
    subscription_type: Option<String>,
}

/// `claude auth status --json` の出力を読んで判定する
pub fn parse_status(json: &str) -> AuthStatus {
    let raw: RawStatus = match serde_json::from_str(json) {
        Ok(raw) => raw,
        Err(e) => return AuthStatus::Error(format!("出力を読めません（{e}）")),
    };

    if !raw.logged_in {
        return AuthStatus::NotLoggedIn;
    }

    // Bedrock・Vertex などを使う設定なら、サブスクは使われない
    if let Some(provider) = raw.api_provider.as_deref()
        && provider != "firstParty"
    {
        return AuthStatus::NotSubscription {
            method: provider.to_string(),
        };
    }

    match raw.auth_method.as_deref() {
        Some("claude.ai") => AuthStatus::Subscription {
            plan: raw.subscription_type.filter(|s| !s.is_empty()),
        },
        Some("api_key") => AuthStatus::NotSubscription {
            method: match raw.api_key_source {
                Some(source) => format!("API キー（{source}）"),
                None => "API キー".into(),
            },
        },
        Some(other) => AuthStatus::NotSubscription {
            method: other.to_string(),
        },
        None => AuthStatus::Error("認証方法が分かりません".into()),
    }
}

/// CLI を呼んで確かめる（数秒かかることがあるので、UI スレッドでは呼ばない）
pub fn check() -> AuthStatus {
    let output = match cli::run("claude", &["auth", "status", "--json"]) {
        Ok(output) => output,
        Err(CliError::NotFound) => return AuthStatus::CliNotFound,
        Err(CliError::Spawn(e)) => return AuthStatus::Error(format!("起動できません（{e}）")),
    };

    // ログインしていないときは終了コード 1 でも JSON を出すので、先に出力を読む
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !stdout.trim().is_empty() {
        return parse_status(&stdout);
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    AuthStatus::Error(format!(
        "終了コード {:?}: {}",
        output.status.code(),
        stderr.trim()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription() {
        let json = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"team"}"#;
        assert_eq!(
            parse_status(json),
            AuthStatus::Subscription {
                plan: Some("team".into())
            }
        );
    }

    #[test]
    fn api_key_is_not_subscription() {
        let json = r#"{"loggedIn":true,"authMethod":"api_key","apiProvider":"firstParty","apiKeySource":"ANTHROPIC_API_KEY"}"#;
        assert_eq!(
            parse_status(json),
            AuthStatus::NotSubscription {
                method: "API キー（ANTHROPIC_API_KEY）".into()
            }
        );
    }

    #[test]
    fn third_party_provider_is_not_subscription() {
        let json = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"bedrock"}"#;
        assert!(!parse_status(json).is_ok());
    }

    #[test]
    fn not_logged_in() {
        let json = r#"{"loggedIn":false,"authMethod":"none","apiProvider":"firstParty"}"#;
        assert_eq!(parse_status(json), AuthStatus::NotLoggedIn);
    }

    #[test]
    fn broken_output() {
        assert!(matches!(parse_status("oops"), AuthStatus::Error(_)));
    }
}
