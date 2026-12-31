//! Backlog に OAuth 2.0 か API キーでアクセスできるかを確かめる。スペースはいくつでも登録できる。
//!
//! スペース（xxx.backlog.jp など）と認証情報は Windows の資格情報マネージャーに保存する。
//! OAuth のログインの流れは `backlog_oauth.rs` にある。
//! API キーは利用者が標準ブラウザで Backlog の「個人設定 > API」を開いて発行し、アプリに貼る。
//!
//! 保存の形（サービス名はどれも `project-bridge`）:
//! - `backlog:<スペース>` … そのスペースの API キー
//! - `backlog-oauth:<スペース>` … そのスペースの OAuth のリフレッシュトークン（あれば API キーより優先する）
//! - `backlog-oauth-app` … OAuth の client_id と client_secret（JSON。全スペースで共通）
//! - `backlog-spaces` … 登録したスペースの一覧（JSON の配列。登録した順）
//!
//! 資格情報 1 件に入る大きさには上限（約 2.5 KB）があるので、キーは 1 件にまとめずスペースごとに分ける。
//! アクセストークンは 1 時間で切れるので保存せず、メモリーにだけ持つ。

use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::backlog_oauth::{self, OAuthApp, Session, TokenError, Tokens};

/// 資格情報マネージャーでの保存名
#[cfg(not(test))]
const KEYRING_SERVICE: &str = "project-bridge";
/// テストでは本物の登録を壊さないよう、別のサービス名を使う
#[cfg(test)]
const KEYRING_SERVICE: &str = "project-bridge-test";
/// 登録したスペースの一覧
const KEYRING_SPACES: &str = "backlog-spaces";
/// OAuth のアプリ（client_id と client_secret）
const KEYRING_OAUTH_APP: &str = "backlog-oauth-app";
/// 1 つしか登録できなかった頃の保存名（読み込むときに新しい形へ移す）
const KEYRING_LEGACY: &str = "backlog";

/// 一覧の読み書きが重ならないようにする（追加と削除を同時に行ったときなど）
static SPACES_LOCK: Mutex<()> = Mutex::new(());

/// スペースごとのアクセストークンと、使える期限
static ACCESS_TOKENS: Mutex<BTreeMap<String, (String, Instant)>> = Mutex::new(BTreeMap::new());

/// 自分のユーザー情報を取る API
pub const MYSELF: &str = "/api/v2/users/myself";

/// Backlog のスペースとして受け付けるドメイン
const BACKLOG_DOMAINS: [&str; 3] = [".backlog.jp", ".backlog.com", ".backlogtool.com"];

/// 保存する接続情報（秘密情報なので Debug は付けない）
#[derive(Clone, PartialEq, Eq, Deserialize)]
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
    /// OAuth のログインが使えない（期限切れ・取り消しなど）
    LoginExpired(String),
    /// 確認に失敗した
    Error(String),
}

impl BacklogStatus {
    /// 画面に出す説明文（スペース名は含めない）
    pub fn message(&self) -> String {
        match self {
            Self::Connected { user } => format!("アクセスできます（{user}）"),
            Self::InvalidKey => "API キーが使えません。発行し直して登録してください".into(),
            Self::LoginExpired(e) => {
                format!("ログインが切れています。接続し直してください（{e}）")
            }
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

/// スペースの OAuth のリフレッシュトークンを入れる保存名
fn oauth_entry_name(space: &str) -> String {
    format!("backlog-oauth:{space}")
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

/// スペースを API キーで登録する（同じスペースがあれば置き換える。OAuth のログインは消す）
pub fn save(credentials: &Credentials) -> Result<(), String> {
    let _lock = SPACES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    write_secret(&key_entry_name(&credentials.space), &credentials.api_key)?;
    delete_oauth(&credentials.space)?;
    let mut spaces = read_space_list()?;
    if add_to_list(&mut spaces, &credentials.space) {
        write_space_list(&spaces)?;
    }
    Ok(())
}

/// スペースの登録を消す（API キーと OAuth のログインも消す。UI スレッドでは呼ばない）
pub fn delete(space: &str) -> Result<(), String> {
    let _lock = SPACES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut spaces = read_space_list()?;
    spaces.retain(|s| s != space);
    write_space_list(&spaces)?;
    delete_oauth(space)?;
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
    /// OAuth のログインが使えない（やり直しが要る）
    LoginExpired(String),
    /// 見つからない（404）
    NotFound,
    /// そのほか（文中の秘密情報は伏せてある）
    Other(String),
}

/// Backlog を呼ぶ HTTP クライアント。接続を使い回せるよう、アプリで 1 つだけ作る
pub(crate) static HTTP_AGENT: LazyLock<ureq::Agent> = LazyLock::new(new_http_agent);

/// 400 台・500 台もエラーにせず、応答として返すクライアントを作る
fn new_http_agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    // 社内プロキシの証明書なども通るよう、Windows の証明書ストアを使う
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        // 転送先のサイトに API キーやトークンを送らない
        .max_redirects(0)
        .build()
        .into()
}

/// Backlog API を GET で呼び、ステータスと応答の本文を返す。`secret` はエラー文に出さない値
fn http_get(
    space: &str,
    path: &str,
    header: (&str, &str),
    secret: &str,
) -> Result<(u16, String), ApiError> {
    let hide = |e: &dyn std::fmt::Display| ApiError::Other(hide_key(&e.to_string(), secret));
    let mut response = HTTP_AGENT
        .get(format!("https://{space}{path}"))
        .header(header.0, header.1)
        .call()
        .map_err(|e| hide(&e))?;
    let body = response.body_mut().read_to_string().map_err(|e| hide(&e))?;
    Ok((response.status().as_u16(), body))
}

fn other_status(status: u16) -> ApiError {
    match status {
        404 => ApiError::NotFound,
        403 => ApiError::Other("権限がありません（HTTP 403）".into()),
        _ => ApiError::Other(format!("HTTP {status}")),
    }
}

/// API キーで呼ぶ。キーは URL に載せず、ヘッダーで送る
fn get_with_key(credentials: &Credentials, path: &str) -> Result<String, ApiError> {
    let key = &credentials.api_key;
    match http_get(&credentials.space, path, ("Backlog-API-Key", key), key)? {
        (200, body) => Ok(body),
        (401 | 403, _) => Err(ApiError::InvalidKey),
        (status, _) => Err(other_status(status)),
    }
}

/// アクセストークンで呼ぶ
fn get_with_token(space: &str, path: &str, token: &str) -> Result<String, ApiError> {
    match http_get(
        space,
        path,
        ("Authorization", &format!("Bearer {token}")),
        token,
    )? {
        (200, body) => Ok(body),
        (401, _) => Err(ApiError::LoginExpired("HTTP 401".into())),
        (status, _) => Err(other_status(status)),
    }
}

/// 登録したスペースの API を、登録したときの方法（OAuth か API キー）で呼ぶ
fn api_get(space: &str, path: &str) -> Result<String, ApiError> {
    if read_secret(&oauth_entry_name(space))
        .map_err(ApiError::Other)?
        .is_none()
    {
        return get_with_key(&load(space).map_err(ApiError::Other)?, path);
    }
    let token = access_token(space, None)?;
    match get_with_token(space, path, &token) {
        // 期限より早く使えなくなっていたら、1 回だけ取り直す
        Err(ApiError::LoginExpired(_)) => {
            get_with_token(space, path, &access_token(space, Some(&token))?)
        }
        result => result,
    }
}

/// 使えるアクセストークンを返す。なければリフレッシュトークンで取り直す。
/// `rejected` は、使えないと分かったトークン（それは返さない）
fn access_token(space: &str, rejected: Option<&str>) -> Result<String, ApiError> {
    // 同時に 2 回更新すると古いリフレッシュトークンを使ってしまうので、終わるまで鍵を持つ
    let mut cache = ACCESS_TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((token, until)) = cache.get(space)
        && Instant::now() < *until
        && Some(token.as_str()) != rejected
    {
        return Ok(token.clone());
    }
    let expired = |why: &str| ApiError::LoginExpired(why.to_string());
    let name = oauth_entry_name(space);
    let refresh_token = read_secret(&name)
        .map_err(ApiError::Other)?
        .ok_or_else(|| expired("ログインが保存されていません"))?;
    let app = load_oauth_app()
        .map_err(ApiError::Other)?
        .ok_or_else(|| expired("client_id と client_secret が保存されていません"))?;
    let tokens = backlog_oauth::refresh(space, &app, &refresh_token).map_err(|e| match e {
        TokenError::Rejected(e) => ApiError::LoginExpired(e),
        TokenError::Other(e) => ApiError::Other(e),
    })?;
    // 更新のたびにリフレッシュトークンが変わることがあるので、新しいものに置き換える
    if let Some(new) = &tokens.refresh_token {
        write_secret(&name, new).map_err(ApiError::Other)?;
    }
    cache.insert(space.to_string(), cache_entry(&tokens));
    Ok(tokens.access_token)
}

/// 期限の少し前に取り直すよう、余裕を引いて覚える
fn cache_entry(tokens: &Tokens) -> (String, Instant) {
    let seconds = tokens.expires_in.saturating_sub(60);
    (
        tokens.access_token.clone(),
        Instant::now() + Duration::from_secs(seconds),
    )
}

/// 保存した OAuth のアプリ（client_id と client_secret）を読む
pub fn load_oauth_app() -> Result<Option<OAuthApp>, String> {
    match read_secret(KEYRING_OAUTH_APP)? {
        Some(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|_| "保存した client_id と client_secret を読めません".into()),
        None => Ok(None),
    }
}

/// ブラウザでの許可を待ち、使えると分かったら保存する（UI スレッドでは呼ばない）
pub fn finish_oauth(session: &Session) -> Result<BacklogStatus, String> {
    let tokens = session.wait()?;
    let status = myself_status(
        &session.space,
        get_with_token(&session.space, MYSELF, &tokens.access_token),
    );
    if status.is_ok() {
        save_oauth(&session.space, &session.app, &tokens)?;
    }
    Ok(status)
}

/// OAuth のログインを保存する。前に登録した API キーは残すが、このスペースでは OAuth を使う
fn save_oauth(space: &str, app: &OAuthApp, tokens: &Tokens) -> Result<(), String> {
    let refresh_token = tokens
        .refresh_token
        .as_ref()
        .ok_or("Backlog からリフレッシュトークンが返りませんでした")?;
    let app_json = serde_json::to_string(app).map_err(|e| e.to_string())?;

    let _lock = SPACES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cache = ACCESS_TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    write_secret(KEYRING_OAUTH_APP, &app_json)?;
    write_secret(&oauth_entry_name(space), refresh_token)?;
    cache.insert(space.to_string(), cache_entry(tokens));
    let mut spaces = read_space_list()?;
    if add_to_list(&mut spaces, space) {
        write_space_list(&spaces)?;
    }
    Ok(())
}

/// OAuth のログインだけを消す
fn delete_oauth(space: &str) -> Result<(), String> {
    let mut cache = ACCESS_TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    cache.remove(space);
    delete_secret(&oauth_entry_name(space))
}

/// 自分のユーザー情報を取った結果を、確認結果にする
fn myself_status(space: &str, result: Result<String, ApiError>) -> BacklogStatus {
    match result {
        Ok(body) => match serde_json::from_str::<Myself>(&body) {
            Ok(me) => BacklogStatus::Connected { user: me.name },
            Err(e) => BacklogStatus::Error(format!("応答を読めません（{e}）")),
        },
        Err(ApiError::InvalidKey) => BacklogStatus::InvalidKey,
        Err(ApiError::LoginExpired(e)) => BacklogStatus::LoginExpired(e),
        Err(ApiError::NotFound) => {
            BacklogStatus::Error(format!("スペース {space} が見つかりません"))
        }
        Err(ApiError::Other(e)) => BacklogStatus::Error(e),
    }
}

/// API キーで自分のユーザー情報を取れるかを確かめる（UI スレッドでは呼ばない）
pub fn verify(credentials: &Credentials) -> BacklogStatus {
    myself_status(&credentials.space, get_with_key(credentials, MYSELF))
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

/// 登録したスペースの API を GET で呼び、応答の JSON を読む（UI スレッドでは呼ばない）
pub fn get_json<T: serde::de::DeserializeOwned>(
    space: &str,
    path: &str,
    query: &[(&str, String)],
) -> Result<T, String> {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(query)
        .finish();
    let body = api_get(space, &format!("{path}?{query}")).map_err(|e| match e {
        ApiError::NotFound => "Backlog に見つかりません".to_string(),
        e => match myself_status(space, Err(e)) {
            BacklogStatus::Error(e) => format!("Backlog から取れませんでした（{e}）"),
            status => format!("{space}: {}", status.message()),
        },
    })?;
    serde_json::from_str(&body).map_err(|e| format!("Backlog の応答を読めません（{e}）"))
}

/// 登録したスペースで、自分が参加しているプロジェクトの一覧を取る（UI スレッドでは呼ばない）
pub fn list_projects(space: &str) -> Result<Vec<Project>, String> {
    match api_get(space, "/api/v2/projects") {
        Ok(body) => parse_projects(&body),
        Err(ApiError::InvalidKey) => Err("API キーが使えません".into()),
        Err(ApiError::LoginExpired(e)) => Err(BacklogStatus::LoginExpired(e).message()),
        Err(ApiError::NotFound) => Err(format!("スペース {space} が見つかりません")),
        Err(ApiError::Other(e)) => Err(e),
    }
}

/// 登録したスペースにアクセスできるかを確かめる（UI スレッドでは呼ばない）
pub fn check(space: &str) -> BacklogStatus {
    myself_status(space, api_get(space, MYSELF))
}

/// エラー文に API キーやトークンが入っていたら伏せる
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
        assert!(load(&b.space).unwrap() == b);

        // 同じスペースを登録し直すと、キーだけ置き換わり、一覧は増えない
        let a2 = Credentials {
            api_key: "KEY-A2".into(),
            ..a.clone()
        };
        save(&a2).unwrap();
        assert_eq!(list_spaces().unwrap().len(), 2);
        assert!(load(&a.space).unwrap() == a2);

        delete(&a.space).unwrap();
        assert_eq!(list_spaces().unwrap(), std::slice::from_ref(&b.space));
        assert!(load(&a.space).is_err());

        // OAuth で接続すると、API キーを残したまま OAuth のログインが加わる
        let app = OAuthApp {
            client_id: "ID-A".into(),
            client_secret: "SECRET-A".into(),
        };
        let tokens = Tokens {
            access_token: "ACCESS-B".into(),
            expires_in: 3600,
            refresh_token: Some("REFRESH-B".into()),
        };
        let refresh_of_b = || read_secret(&oauth_entry_name(&b.space)).unwrap();
        save_oauth(&b.space, &app, &tokens).unwrap();
        assert_eq!(list_spaces().unwrap(), std::slice::from_ref(&b.space));
        assert_eq!(refresh_of_b().as_deref(), Some("REFRESH-B"));
        assert!(load_oauth_app().unwrap() == Some(app.clone()));
        assert_eq!(access_token(&b.space, None).ok().unwrap(), "ACCESS-B");

        // API キーで登録し直すと、OAuth のログインは消える
        save(&b).unwrap();
        assert!(refresh_of_b().is_none());

        // 片付け
        save_oauth(&b.space, &app, &tokens).unwrap();
        delete(&b.space).unwrap();
        assert!(refresh_of_b().is_none());
        delete_secret(KEYRING_OAUTH_APP).unwrap();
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
