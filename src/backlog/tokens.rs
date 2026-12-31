//! OAuth のトークン。アクセストークンはメモリーに、リフレッシュトークンは資格情報マネージャーに持つ。

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::oauth::{self, OAuthApp, TokenError, Tokens};
use super::secrets;

/// OAuth のアプリ（client_id と client_secret）
pub const KEYRING_OAUTH_APP: &str = "backlog-oauth-app";

/// スペースごとのアクセストークンと、使える期限
static ACCESS_TOKENS: Mutex<BTreeMap<String, (String, Instant)>> = Mutex::new(BTreeMap::new());

/// スペースの OAuth のリフレッシュトークンを入れる保存名
pub fn entry_name(space: &str) -> String {
    format!("backlog-oauth:{space}")
}

/// 使えるアクセストークンを返す。なければリフレッシュトークンで取り直す。
/// `rejected` は、使えないと分かったトークン（それは返さない）
pub fn access_token(space: &str, rejected: Option<&str>) -> Result<String, TokenError> {
    // 同時に 2 回更新すると古いリフレッシュトークンを使ってしまうので、終わるまで鍵を持つ
    let mut cache = ACCESS_TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((token, until)) = cache.get(space)
        && Instant::now() < *until
        && Some(token.as_str()) != rejected
    {
        return Ok(token.clone());
    }
    let expired = |why: &str| TokenError::Rejected(why.to_string());
    let name = entry_name(space);
    let refresh_token = secrets::read(&name)
        .map_err(TokenError::Other)?
        .ok_or_else(|| expired("ログインが保存されていません"))?;
    let app = load_app()
        .map_err(TokenError::Other)?
        .ok_or_else(|| expired("client_id と client_secret が保存されていません"))?;
    let tokens = oauth::refresh(space, &app, &refresh_token)?;
    // 更新のたびにリフレッシュトークンが変わることがあるので、新しいものに置き換える
    if let Some(new) = &tokens.refresh_token {
        secrets::write(&name, new).map_err(TokenError::Other)?;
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
pub fn load_app() -> Result<Option<OAuthApp>, String> {
    match secrets::read(KEYRING_OAUTH_APP)? {
        Some(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|_| "保存した client_id と client_secret を読めません".into()),
        None => Ok(None),
    }
}

/// OAuth のログインで登録してあるか
pub fn has_login(space: &str) -> Result<bool, String> {
    Ok(secrets::read(&entry_name(space))?.is_some())
}

/// OAuth のアプリと、スペースのトークンを保存する
pub fn save(space: &str, app: &OAuthApp, tokens: &Tokens) -> Result<(), String> {
    let refresh_token = tokens
        .refresh_token
        .as_ref()
        .ok_or("Backlog からリフレッシュトークンが返りませんでした")?;
    let app_json = serde_json::to_string(app).map_err(|e| e.to_string())?;

    let mut cache = ACCESS_TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    secrets::write(KEYRING_OAUTH_APP, &app_json)?;
    secrets::write(&entry_name(space), refresh_token)?;
    cache.insert(space.to_string(), cache_entry(tokens));
    Ok(())
}

/// スペースの OAuth のログインだけを消す（アプリは残す）
pub fn delete(space: &str) -> Result<(), String> {
    let mut cache = ACCESS_TOKENS.lock().unwrap_or_else(|e| e.into_inner());
    cache.remove(space);
    secrets::delete(&entry_name(space))
}
