//! Backlog の OAuth 2.0（Authorization Code Grant）でログインする。
//!
//! 流れ:
//! 1. `start` … この PC の中だけで待ち受けを始め、許可のページの URL を作る
//! 2. 呼び出し側が、その URL を標準ブラウザで開く
//! 3. `Session::wait` … ブラウザが `REDIRECT_URI` に戻ってくるのを待ち、受け取ったコードをトークンに換える
//!
//! 保存はここでは行わない（`backlog.rs` が資格情報マネージャーに入れる）。

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use url::Url;

/// 許可の結果を受け取るポート
const REDIRECT_PORT: u16 = 48620;
/// Nulab の開発者ページに登録しておくリダイレクト先（1 文字でも違うと、許可のページが 404 になる）
pub const REDIRECT_URI: &str = "http://localhost:48620/callback";
/// ブラウザでの許可を待つ時間
const WAIT_LIMIT: Duration = Duration::from_secs(300);
/// 受け取るリクエストの大きさの上限
const REQUEST_LIMIT: usize = 16 * 1024;

/// Nulab の開発者ページで登録したアプリ（秘密情報なので Debug は付けない）
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthApp {
    pub client_id: String,
    pub client_secret: String,
}

/// トークンの発行・更新の応答（秘密情報なので Debug は付けない）
#[derive(Clone, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    /// アクセストークンが使える秒数
    pub expires_in: u64,
    pub refresh_token: Option<String>,
}

/// トークンを取れなかった理由
pub enum TokenError {
    /// Backlog に断られた（リフレッシュトークンや client_secret が使えないなど）
    Rejected(String),
    /// 通信できないなど
    Other(String),
}

impl TokenError {
    pub fn message(self) -> String {
        match self {
            Self::Rejected(e) => format!("Backlog にログインを断られました（{e}）"),
            Self::Other(e) => e,
        }
    }
}

/// ブラウザでの許可を待っている 1 回分のログイン
pub struct Session {
    pub space: String,
    pub app: OAuthApp,
    /// 標準ブラウザで開くページ
    pub url: String,
    state: String,
    listeners: Vec<TcpListener>,
    cancel: Arc<AtomicBool>,
}

/// 待ち受けを始める。`cancel` を true にすると `Session::wait` が途中で終わる
pub fn start(space: &str, app: OAuthApp, cancel: Arc<AtomicBool>) -> Result<Session, String> {
    // ループバックだけで待ち受けるので、ほかの PC からはつながらない
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, REDIRECT_PORT)).map_err(|e| {
        format!("ポート {REDIRECT_PORT} で待ち受けできません。ほかのアプリが使っていないか確かめてください（{e}）")
    })?;
    let mut listeners = vec![v4];
    // localhost は IPv6 で開かれることもある。IPv6 が無効な PC では使えないので、そのときは IPv4 だけにする
    match TcpListener::bind((Ipv6Addr::LOCALHOST, REDIRECT_PORT)) {
        Ok(v6) => listeners.push(v6),
        Err(e) if e.kind() == ErrorKind::AddrInUse => {
            return Err(format!(
                "ポート {REDIRECT_PORT} をほかのアプリが使っています"
            ));
        }
        Err(_) => {}
    }
    let state = random_state()?;
    Ok(Session {
        url: authorize_url(space, &app.client_id, &state)?,
        space: space.to_string(),
        app,
        state,
        listeners,
        cancel,
    })
}

impl Session {
    /// ブラウザが戻ってくるのを待ち、トークンに換える（UI スレッドでは呼ばない）
    pub fn wait(&self) -> Result<Tokens, String> {
        let code = self.wait_for_code()?;
        let tokens = request_tokens(
            &self.space,
            &self.app,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", REDIRECT_URI),
            ],
        )
        .map_err(TokenError::message)?;
        Ok(tokens)
    }

    fn wait_for_code(&self) -> Result<String, String> {
        for listener in &self.listeners {
            listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        }
        let deadline = Instant::now() + WAIT_LIMIT;
        while Instant::now() < deadline {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("ログインをやめました".into());
            }
            for listener in &self.listeners {
                // つながっても中身を読めないもの（ブラウザの先読みなど）は無視して待ち続ける
                if let Ok((stream, _)) = listener.accept()
                    && let Some(result) = self.handle(stream)
                {
                    return result;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("時間内にブラウザで許可されませんでした。もう一度やり直してください".into())
    }

    /// 1 つの接続に応える。このログインの結果でなければ None
    fn handle(&self, mut stream: TcpStream) -> Option<Result<String, String>> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .ok()?;
        let target = read_target(&mut stream)?;
        let result = parse_callback(&target, &self.state);
        let (status, text) = match &result {
            Some(Ok(_)) => (
                "200 OK",
                "許可を受け取りました。このページを閉じて、project-bridge に戻ってください。",
            ),
            Some(Err(_)) => (
                "200 OK",
                "許可されませんでした。project-bridge に戻ってください。",
            ),
            None => ("404 Not Found", "ページがありません。"),
        };
        let body = format!(
            "<!DOCTYPE html><html lang=\"ja\"><meta charset=\"utf-8\"><title>project-bridge</title><p>{text}</p></html>"
        );
        // 応答を返せなくても、結果は受け取れているので続ける
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        result
    }
}

/// リフレッシュトークンで、新しいアクセストークンを取る（UI スレッドでは呼ばない）
pub fn refresh(space: &str, app: &OAuthApp, refresh_token: &str) -> Result<Tokens, TokenError> {
    request_tokens(
        space,
        app,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ],
    )
}

fn random_state() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("乱数を作れません（{e}）"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn authorize_url(space: &str, client_id: &str, state: &str) -> Result<String, String> {
    Url::parse_with_params(
        &format!("https://{space}/OAuth2AccessRequest.action"),
        [
            ("response_type", "code"),
            ("client_id", client_id),
            ("redirect_uri", REDIRECT_URI),
            ("state", state),
        ],
    )
    .map(String::from)
    .map_err(|e| e.to_string())
}

/// HTTP リクエストを読み、1 行目のパス（`/callback?...`）を取り出す
fn read_target(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::new();
    let mut buffer = [0u8; 2048];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut buffer).ok()?;
        if n == 0 || request.len() + n > REQUEST_LIMIT {
            return None;
        }
        request.extend_from_slice(&buffer[..n]);
    }
    let text = String::from_utf8_lossy(&request);
    let mut words = text.lines().next()?.split(' ');
    (words.next()? == "GET").then_some(())?;
    words.next().map(str::to_string)
}

/// 戻ってきた URL からコードを取り出す。このログインのもの（`state` が同じ）でなければ None
fn parse_callback(target: &str, state: &str) -> Option<Result<String, String>> {
    let url = Url::parse("http://localhost").ok()?.join(target).ok()?;
    if url.path() != "/callback" {
        return None;
    }
    let get = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    let returned = get("state");
    // 断られたときは state が付かないこともあり得るので、違う値が付いているときだけ無視する
    if let Some(error) = get("error") {
        return returned
            .is_none_or(|s| s == state)
            .then(|| Err(format!("ブラウザで許可されませんでした（{error}）")));
    }
    if returned.as_deref() != Some(state) {
        return None;
    }
    get("code").filter(|code| !code.is_empty()).map(Ok)
}

fn request_tokens(
    space: &str,
    app: &OAuthApp,
    params: &[(&str, &str)],
) -> Result<Tokens, TokenError> {
    let mut form = params.to_vec();
    form.push(("client_id", &app.client_id));
    form.push(("client_secret", &app.client_secret));

    let url = format!("https://{space}/api/v2/oauth2/token");
    let mut response = crate::backlog::http_agent()
        .post(&url)
        .send_form(form)
        .map_err(|e| TokenError::Other(format!("Backlog に接続できません（{e}）")))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| TokenError::Other(format!("Backlog の応答を読めません（{e}）")))?;
    match status {
        // 応答の中身は秘密情報なので、読めなくてもエラー文に入れない
        200 => serde_json::from_str(&body)
            .map_err(|_| TokenError::Other("トークンの応答を読めません".into())),
        400 | 401 | 403 => Err(TokenError::Rejected(rejection_reason(status, &body))),
        _ => Err(TokenError::Other(format!(
            "トークンを取れませんでした（HTTP {status}）"
        ))),
    }
}

/// 断られた理由。応答のうち、決まった形のエラーコードだけを使う（送った秘密情報が混ざらないように）
fn rejection_reason(status: u16, body: &str) -> String {
    let code = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_string))
        .filter(|code| {
            code.len() <= 40 && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        });
    match code.as_deref() {
        Some("invalid_client") => {
            "client_id か client_secret が正しくありません: invalid_client".into()
        }
        Some(code) => format!("HTTP {status}: {code}"),
        None => format!("HTTP {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorize_url_escapes_parameters() {
        assert_eq!(
            authorize_url("example.backlog.jp", "ID&A", "STATE").unwrap(),
            "https://example.backlog.jp/OAuth2AccessRequest.action?response_type=code&client_id=ID%26A&redirect_uri=http%3A%2F%2Flocalhost%3A48620%2Fcallback&state=STATE"
        );
    }

    #[test]
    fn redirect_uri_matches_port() {
        assert_eq!(
            Url::parse(REDIRECT_URI).unwrap().port(),
            Some(REDIRECT_PORT)
        );
    }

    #[test]
    fn states_are_long_and_differ() {
        let a = random_state().unwrap();
        assert_eq!(a.len(), 64);
        assert_ne!(a, random_state().unwrap());
    }

    #[test]
    fn callback_needs_matching_state() {
        assert_eq!(
            parse_callback("/callback?code=CODE%2BA&state=S", "S"),
            Some(Ok("CODE+A".into()))
        );
        assert_eq!(parse_callback("/callback?code=CODE&state=X", "S"), None);
        assert_eq!(parse_callback("/callback?code=CODE", "S"), None);
        assert_eq!(parse_callback("/favicon.ico", "S"), None);
        assert!(matches!(
            parse_callback("/callback?error=access_denied&state=S", "S"),
            Some(Err(_))
        ));
        assert_eq!(parse_callback("/callback?error=x&state=X", "S"), None);
    }

    #[test]
    fn rejection_reason_does_not_leak_body() {
        assert_eq!(
            rejection_reason(400, r#"{"error":"invalid_grant"}"#),
            "HTTP 400: invalid_grant"
        );
        assert_eq!(
            rejection_reason(400, r#"{"error":"SECRET-A is bad"}"#),
            "HTTP 400"
        );
        assert_eq!(rejection_reason(401, "SECRET-A"), "HTTP 401");
    }

    /// 実際に待ち受けて、違う state を無視し、正しいものだけを受け取る（空いているポートを使う）
    #[test]
    fn receives_code_from_browser() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let session = Session {
            space: "example.backlog.jp".into(),
            app: OAuthApp {
                client_id: "ID-A".into(),
                client_secret: "SECRET-A".into(),
            },
            url: String::new(),
            state: "S".into(),
            listeners: vec![listener],
            cancel: Arc::default(),
        };
        let browser = std::thread::spawn(move || {
            let get = |target: &str| {
                let mut stream = TcpStream::connect(address).unwrap();
                write!(stream, "GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).unwrap();
                response
            };
            (
                get("/callback?code=BAD&state=X"),
                get("/callback?code=CODE-A&state=S"),
            )
        });
        assert_eq!(session.wait_for_code(), Ok("CODE-A".into()));
        let (bad, good) = browser.join().unwrap();
        assert!(bad.starts_with("HTTP/1.1 404"));
        assert!(good.starts_with("HTTP/1.1 200"));
        assert!(!good.contains("CODE-A"));

        session.cancel.store(true, Ordering::Relaxed);
        assert!(session.wait_for_code().is_err());
    }
}
