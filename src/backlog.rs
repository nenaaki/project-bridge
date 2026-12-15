//! Backlog に API キーでアクセスできるかを確かめる。スペースはいくつでも登録できる。
//!
//! スペース（xxx.backlog.jp など）と API キーは Windows の資格情報マネージャーに保存する。
//! API キーは利用者が標準ブラウザで Backlog の「個人設定 > API」を開いて発行し、アプリに貼る。
//!
//! 保存の形（サービス名はどれも `project-bridge`）:
//! - `backlog:<スペース>` … そのスペースの API キー
//! - `backlog-spaces` … 登録したスペースの一覧（JSON の配列。登録した順）
//!
//! 資格情報 1 件に入る大きさには上限（約 2.5 KB）があるので、キーは 1 件にまとめずスペースごとに分ける。

use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// 資格情報マネージャーでの保存名
#[cfg(not(test))]
const KEYRING_SERVICE: &str = "project-bridge";
/// テストでは本物の登録を壊さないよう、別のサービス名を使う
#[cfg(test)]
const KEYRING_SERVICE: &str = "project-bridge-test";
/// 登録したスペースの一覧
const KEYRING_SPACES: &str = "backlog-spaces";
/// 1 つしか登録できなかった頃の保存名（読み込むときに新しい形へ移す）
const KEYRING_LEGACY: &str = "backlog";

/// 一覧の読み書きが重ならないようにする（追加と削除を同時に行ったときなど）
static SPACES_LOCK: Mutex<()> = Mutex::new(());

/// Backlog のスペースとして受け付けるドメイン
const BACKLOG_DOMAINS: [&str; 3] = [".backlog.jp", ".backlog.com", ".backlogtool.com"];

/// 保存する接続情報
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    /// スペースのホスト名（例: example.backlog.jp）
    pub space: String,
    pub api_key: String,
}

/// 1 つのスペースの確認結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BacklogStatus {
    /// アクセスできる（`user` はそのスペースでの自分の名前）
    Connected { user: String },
    /// API キーが使えない（削除された・権限がないなど）
    InvalidKey,
    /// 確認に失敗した
    Error(String),
}

impl BacklogStatus {
    /// 画面に出す説明文（スペース名は含めない）
    pub fn message(&self) -> String {
        match self {
            Self::Connected { user } => format!("アクセスできます（{user}）"),
            Self::InvalidKey => "API キーが使えません。発行し直して登録してください".into(),
            Self::Error(e) => format!("確認に失敗しました: {e}"),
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

fn keyring_entry(user: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, user).map_err(|e| e.to_string())
}

/// スペースの API キーを入れる保存名
fn key_entry_name(space: &str) -> String {
    format!("backlog:{space}")
}

/// 資格情報を読む（なければ None）
fn read_secret(user: &str) -> Result<Option<String>, String> {
    match keyring_entry(user)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("資格情報マネージャーを読めません（{e}）")),
    }
}

fn write_secret(user: &str, value: &str) -> Result<(), String> {
    keyring_entry(user)?
        .set_password(value)
        .map_err(|e| format!("資格情報マネージャーに保存できません（{e}）"))
}

fn delete_secret(user: &str) -> Result<(), String> {
    match keyring_entry(user)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("資格情報マネージャーから消せません（{e}）")),
    }
}

fn read_space_list() -> Result<Vec<String>, String> {
    match read_secret(KEYRING_SPACES)? {
        Some(json) => serde_json::from_str(&json)
            .map_err(|e| format!("登録したスペースの一覧を読めません（{e}）")),
        None => Ok(Vec::new()),
    }
}

fn write_space_list(spaces: &[String]) -> Result<(), String> {
    let json = serde_json::to_string(spaces).map_err(|e| e.to_string())?;
    write_secret(KEYRING_SPACES, &json)
}

/// 一覧に `space` を足す（すでにあれば何もしない）
fn add_to_list(spaces: &mut Vec<String>, space: &str) -> bool {
    if spaces.iter().any(|s| s == space) {
        false
    } else {
        spaces.push(space.to_string());
        true
    }
}

/// 1 つしか登録できなかった頃の保存があれば、新しい形へ移す
fn migrate_legacy(spaces: &mut Vec<String>) -> Result<(), String> {
    let Some(json) = read_secret(KEYRING_LEGACY)? else {
        return Ok(());
    };
    if let Ok(old) = serde_json::from_str::<Credentials>(&json) {
        write_secret(&key_entry_name(&old.space), &old.api_key)?;
        if add_to_list(spaces, &old.space) {
            write_space_list(spaces)?;
        }
    }
    delete_secret(KEYRING_LEGACY)
}

/// 登録したスペースを、登録した順に返す
pub fn list_spaces() -> Result<Vec<String>, String> {
    let _lock = SPACES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut spaces = read_space_list()?;
    migrate_legacy(&mut spaces)?;
    Ok(spaces)
}

/// 登録したスペースの API キーを読む
fn load(space: &str) -> Result<Credentials, String> {
    match read_secret(&key_entry_name(space))? {
        Some(api_key) => Ok(Credentials {
            space: space.to_string(),
            api_key,
        }),
        None => Err("保存した API キーが見つかりません。登録し直してください".into()),
    }
}

/// スペースを登録する（同じスペースがあれば API キーを置き換える）
pub fn save(credentials: &Credentials) -> Result<(), String> {
    let _lock = SPACES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    write_secret(&key_entry_name(&credentials.space), &credentials.api_key)?;
    let mut spaces = read_space_list()?;
    if add_to_list(&mut spaces, &credentials.space) {
        write_space_list(&spaces)?;
    }
    Ok(())
}

/// スペースの登録を消す（API キーも消す）
pub fn delete(space: &str) -> Result<(), String> {
    let _lock = SPACES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut spaces = read_space_list()?;
    spaces.retain(|s| s != space);
    write_space_list(&spaces)?;
    delete_secret(&key_entry_name(space))
}

/// `GET /api/v2/users/myself` の応答のうち、使う項目だけ
#[derive(Debug, Deserialize)]
struct Myself {
    name: String,
}

/// Backlog API を呼んだときの失敗
enum ApiError {
    /// API キーが使えない（401・403）
    InvalidKey,
    /// 見つからない（404）
    NotFound,
    /// そのほか（文中の API キーは伏せてある）
    Other(String),
}

/// Backlog API を GET で呼び、応答の本文を返す
fn api_get(credentials: &Credentials, path: &str) -> Result<String, ApiError> {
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

    let url = format!("https://{}{path}", credentials.space);
    let hide = |e: &dyn std::fmt::Display| hide_key(&e.to_string(), &credentials.api_key);
    match agent.get(&url).query("apiKey", &credentials.api_key).call() {
        Ok(mut response) => response
            .body_mut()
            .read_to_string()
            .map_err(|e| ApiError::Other(hide(&e))),
        Err(ureq::Error::StatusCode(401 | 403)) => Err(ApiError::InvalidKey),
        Err(ureq::Error::StatusCode(404)) => Err(ApiError::NotFound),
        Err(e) => Err(ApiError::Other(hide(&e))),
    }
}

/// API キーで自分のユーザー情報を取れるかを確かめる（UI スレッドでは呼ばない）
pub fn verify(credentials: &Credentials) -> BacklogStatus {
    match api_get(credentials, "/api/v2/users/myself") {
        Ok(body) => match serde_json::from_str::<Myself>(&body) {
            Ok(me) => BacklogStatus::Connected { user: me.name },
            Err(e) => BacklogStatus::Error(format!("応答を読めません（{e}）")),
        },
        Err(ApiError::InvalidKey) => BacklogStatus::InvalidKey,
        Err(ApiError::NotFound) => {
            BacklogStatus::Error(format!("スペース {} が見つかりません", credentials.space))
        }
        Err(ApiError::Other(e)) => BacklogStatus::Error(e),
    }
}

/// Backlog のプロジェクト
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: u64,
    /// プロジェクトキー（例: PROJ）
    pub project_key: String,
    pub name: String,
    #[serde(default)]
    pub archived: bool,
}

/// `GET /api/v2/projects` の応答を読み、アーカイブ済みを除く
pub fn parse_projects(body: &str) -> Result<Vec<Project>, String> {
    let projects: Vec<Project> =
        serde_json::from_str(body).map_err(|e| format!("プロジェクト一覧を読めません（{e}）"))?;
    Ok(projects.into_iter().filter(|p| !p.archived).collect())
}

/// 登録したスペースで、自分が参加しているプロジェクトの一覧を取る（UI スレッドでは呼ばない）
pub fn list_projects(space: &str) -> Result<Vec<Project>, String> {
    let credentials = load(space)?;
    match api_get(&credentials, "/api/v2/projects") {
        Ok(body) => parse_projects(&body),
        Err(ApiError::InvalidKey) => Err("API キーが使えません".into()),
        Err(ApiError::NotFound) => Err(format!("スペース {space} が見つかりません")),
        Err(ApiError::Other(e)) => Err(e),
    }
}

/// 登録したスペースの API キーを読んで確かめる（UI スレッドでは呼ばない）
pub fn check(space: &str) -> BacklogStatus {
    match load(space) {
        Ok(credentials) => verify(&credentials),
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
    fn add_to_list_keeps_order_and_skips_duplicates() {
        let mut spaces = vec!["a.backlog.jp".to_string()];
        assert!(add_to_list(&mut spaces, "b.backlog.com"));
        assert!(!add_to_list(&mut spaces, "a.backlog.jp"));
        assert_eq!(spaces, ["a.backlog.jp", "b.backlog.com"]);
    }

    #[test]
    fn key_entry_names_differ_per_space() {
        assert_eq!(key_entry_name("a.backlog.jp"), "backlog:a.backlog.jp");
        assert_ne!(
            key_entry_name("a.backlog.jp"),
            key_entry_name("b.backlog.jp")
        );
    }

    /// 資格情報マネージャーに実際に保存・読み出し・削除する（サービス名は project-bridge-test）
    #[test]
    fn stores_multiple_spaces_in_credential_manager() {
        let a = Credentials {
            space: "test-a.backlog.jp".into(),
            api_key: "KEY-A".into(),
        };
        let b = Credentials {
            space: "test-b.backlog.com".into(),
            api_key: "KEY-B".into(),
        };
        // 前に失敗したテストの残りを消しておく
        for space in list_spaces().unwrap() {
            delete(&space).unwrap();
        }
        delete_secret(KEYRING_SPACES).unwrap();

        save(&a).unwrap();
        save(&b).unwrap();
        assert_eq!(list_spaces().unwrap(), [a.space.clone(), b.space.clone()]);
        assert_eq!(load(&b.space).unwrap(), b);

        // 同じスペースを登録し直すと、キーだけ置き換わり、一覧は増えない
        let a2 = Credentials {
            api_key: "KEY-A2".into(),
            ..a.clone()
        };
        save(&a2).unwrap();
        assert_eq!(list_spaces().unwrap().len(), 2);
        assert_eq!(load(&a.space).unwrap(), a2);

        delete(&a.space).unwrap();
        assert_eq!(list_spaces().unwrap(), std::slice::from_ref(&b.space));
        assert!(load(&a.space).is_err());

        // 片付け
        delete(&b.space).unwrap();
        delete_secret(KEYRING_SPACES).unwrap();
        assert!(read_secret(&key_entry_name(&b.space)).unwrap().is_none());
    }

    #[test]
    fn parses_projects_and_skips_archived() {
        let body = r#"[
            {"id":1,"projectKey":"APP","name":"アプリ","archived":false,"chartEnabled":true},
            {"id":2,"projectKey":"OLD","name":"昔の","archived":true}
        ]"#;
        let projects = parse_projects(body).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].project_key, "APP");
        assert_eq!(projects[0].id, 1);
    }

    #[test]
    fn hides_key() {
        assert_eq!(
            hide_key("url?apiKey=SECRET failed", "SECRET"),
            "url?apiKey=*** failed"
        );
    }
}
