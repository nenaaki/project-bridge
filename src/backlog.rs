//! Backlog に API キーでアクセスできるかを確かめる。
//!
//! スペース（xxx.backlog.jp など）と API キーは Windows の資格情報マネージャーに保存する。
//! API キーは利用者が標準ブラウザで Backlog の「個人設定 > API」を開いて発行し、アプリに貼る。

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// 資格情報マネージャーでの保存名
const KEYRING_SERVICE: &str = "project-bridge";
const KEYRING_USER: &str = "backlog";

/// Backlog のスペースとして受け付けるドメイン
const BACKLOG_DOMAINS: [&str; 3] = [".backlog.jp", ".backlog.com", ".backlogtool.com"];

/// 保存する接続情報
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    /// スペースのホスト名（例: example.backlog.jp）
    pub space: String,
    pub api_key: String,
}

/// 確認の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BacklogStatus {
    /// アクセスできる
    Connected { space: String, user: String },
    /// まだ設定していない
    NotConfigured,
    /// API キーが使えない（削除された・権限がないなど）
    InvalidKey { space: String },
    /// 確認に失敗した
    Error(String),
}

impl BacklogStatus {
    /// 画面に出す説明文
    pub fn message(&self) -> String {
        match self {
            Self::Connected { space, user } => {
                format!("Backlog にアクセスできます（{user} @ {space}）")
            }
            Self::NotConfigured => "Backlog の API キーを設定してください".into(),
            Self::InvalidKey { space } => {
                format!("{space} の API キーが使えません。発行し直して設定してください")
            }
            Self::Error(e) => format!("Backlog の確認に失敗しました: {e}"),
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }
}

/// 入力されたスペース（URL でもホスト名でもよい）からホスト名を取り出す
pub fn normalize_space(input: &str) -> Result<String, String> {
    let s = input.trim();
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let host = s
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    let Some(name) = BACKLOG_DOMAINS
        .iter()
        .find_map(|domain| host.strip_suffix(domain))
    else {
        return Err("スペースは xxx.backlog.jp・xxx.backlog.com の形で入れてください".into());
    };
    let valid_name =
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !valid_name {
        return Err(format!("スペース名「{name}」が正しくありません"));
    }
    Ok(host)
}

/// API キーを発行するページ（個人設定 > API）
pub fn api_settings_url(space: &str) -> String {
    format!("https://{space}/EditApiSettings.action")
}

fn keyring_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| e.to_string())
}

/// 保存した接続情報を読む
pub fn load() -> Result<Option<Credentials>, String> {
    match keyring_entry()?.get_password() {
        Ok(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| format!("保存した設定を読めません（{e}）")),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("資格情報マネージャーを読めません（{e}）")),
    }
}

/// 接続情報を保存する
pub fn save(credentials: &Credentials) -> Result<(), String> {
    let json = serde_json::to_string(credentials).map_err(|e| e.to_string())?;
    keyring_entry()?
        .set_password(&json)
        .map_err(|e| format!("資格情報マネージャーに保存できません（{e}）"))
}

/// 保存した接続情報を消す
pub fn delete() -> Result<(), String> {
    match keyring_entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("資格情報マネージャーから消せません（{e}）")),
    }
}

/// `GET /api/v2/users/myself` の応答のうち、使う項目だけ
#[derive(Debug, Deserialize)]
struct Myself {
    name: String,
}

/// API キーで自分のユーザー情報を取れるかを確かめる（UI スレッドでは呼ばない）
pub fn verify(credentials: &Credentials) -> BacklogStatus {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    // 社内プロキシの証明書なども通るよう、Windows の証明書ストアを使う
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();

    let url = format!("https://{}/api/v2/users/myself", credentials.space);
    let result = agent.get(&url).query("apiKey", &credentials.api_key).call();

    match result {
        Ok(mut response) => match response.body_mut().read_to_string() {
            Ok(body) => match serde_json::from_str::<Myself>(&body) {
                Ok(me) => BacklogStatus::Connected {
                    space: credentials.space.clone(),
                    user: me.name,
                },
                Err(e) => BacklogStatus::Error(format!("応答を読めません（{e}）")),
            },
            Err(e) => BacklogStatus::Error(hide_key(&e.to_string(), &credentials.api_key)),
        },
        Err(ureq::Error::StatusCode(401 | 403)) => BacklogStatus::InvalidKey {
            space: credentials.space.clone(),
        },
        Err(ureq::Error::StatusCode(404)) => {
            BacklogStatus::Error(format!("スペース {} が見つかりません", credentials.space))
        }
        Err(e) => BacklogStatus::Error(hide_key(&e.to_string(), &credentials.api_key)),
    }
}

/// 保存した接続情報を読んで確かめる（UI スレッドでは呼ばない）
pub fn check() -> BacklogStatus {
    match load() {
        Ok(Some(credentials)) => verify(&credentials),
        Ok(None) => BacklogStatus::NotConfigured,
        Err(e) => BacklogStatus::Error(e),
    }
}

/// エラー文に URL ごと API キーが入ることがあるので伏せる
fn hide_key(text: &str, api_key: &str) -> String {
    if api_key.is_empty() {
        text.to_string()
    } else {
        text.replace(api_key, "***")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_accepts_host_and_url() {
        assert_eq!(
            normalize_space("example.backlog.jp").unwrap(),
            "example.backlog.jp"
        );
        assert_eq!(
            normalize_space(" https://Example.backlog.com/dashboard ").unwrap(),
            "example.backlog.com"
        );
    }

    #[test]
    fn normalize_rejects_other_hosts() {
        assert!(normalize_space("example.com").is_err());
        assert!(normalize_space("evil.com/.backlog.jp").is_err());
        assert!(normalize_space(".backlog.jp").is_err());
        assert!(normalize_space("a.b.backlog.jp").is_err());
    }

    #[test]
    fn hides_key() {
        assert_eq!(
            hide_key("url?apiKey=SECRET failed", "SECRET"),
            "url?apiKey=*** failed"
        );
    }
}
