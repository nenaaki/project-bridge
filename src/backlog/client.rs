//! Backlog API の呼び出し（GET だけ）と、アクセスできるかの確認。

use serde::Deserialize;

use super::http::HTTP_AGENT;
use super::oauth::{Session, TokenError};
use super::spaces::{self, Credentials};
use super::tokens;

/// 自分のユーザー情報を取る API
pub const MYSELF: &str = "/api/v2/users/myself";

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

impl From<TokenError> for ApiError {
    fn from(error: TokenError) -> Self {
        match error {
            TokenError::Rejected(e) => Self::LoginExpired(e),
            TokenError::Other(e) => Self::Other(e),
        }
    }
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
    if !tokens::has_login(space).map_err(ApiError::Other)? {
        return get_with_key(&spaces::load(space).map_err(ApiError::Other)?, path);
    }
    let token = tokens::access_token(space, None)?;
    match get_with_token(space, path, &token) {
        // 期限より早く使えなくなっていたら、1 回だけ取り直す
        Err(ApiError::LoginExpired(_)) => {
            get_with_token(space, path, &tokens::access_token(space, Some(&token))?)
        }
        result => result,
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
        spaces::save_oauth(&session.space, &session.app, &tokens)?;
    }
    Ok(status)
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
