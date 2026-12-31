//! 登録した Backlog のスペース。

use std::sync::Mutex;

use serde::Deserialize;

use super::oauth::{OAuthApp, Tokens};
use super::{secrets, tokens};

/// 登録したスペースの一覧
const KEYRING_SPACES: &str = "backlog-spaces";

/// 1 つしか登録できなかった頃の保存名（読み込むときに新しい形へ移す）
const KEYRING_LEGACY: &str = "backlog";

/// 一覧の読み書きが重ならないようにする（追加と削除を同時に行ったときなど）
static SPACES_LOCK: Mutex<()> = Mutex::new(());

/// Backlog のスペースとして受け付けるドメイン
const BACKLOG_DOMAINS: [&str; 3] = [".backlog.jp", ".backlog.com", ".backlogtool.com"];

/// 保存する接続情報（秘密情報なので Debug は付けない）
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Credentials {
    /// スペースのホスト名（例: example.backlog.jp）
    pub space: String,
    pub api_key: String,
}

/// 入力されたスペース（URL でもホスト名でもよい）からホスト名を取り出す
pub fn normalize(input: &str) -> Result<String, String> {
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

/// スペースの API キーを入れる保存名
fn key_entry_name(space: &str) -> String {
    format!("backlog:{space}")
}

fn read_space_list() -> Result<Vec<String>, String> {
    match secrets::read(KEYRING_SPACES)? {
        Some(json) => serde_json::from_str(&json)
            .map_err(|e| format!("登録したスペースの一覧を読めません（{e}）")),
        None => Ok(Vec::new()),
    }
}

fn write_space_list(spaces: &[String]) -> Result<(), String> {
    let json = serde_json::to_string(spaces).map_err(|e| e.to_string())?;
    secrets::write(KEYRING_SPACES, &json)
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
    let Some(json) = secrets::read(KEYRING_LEGACY)? else {
        return Ok(());
    };
    if let Ok(old) = serde_json::from_str::<Credentials>(&json) {
        secrets::write(&key_entry_name(&old.space), &old.api_key)?;
        if add_to_list(spaces, &old.space) {
            write_space_list(spaces)?;
        }
    }
    secrets::delete(KEYRING_LEGACY)
}

/// 登録したスペースを、登録した順に返す
pub fn list() -> Result<Vec<String>, String> {
    let _lock = SPACES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut spaces = read_space_list()?;
    migrate_legacy(&mut spaces)?;
    Ok(spaces)
}

/// 登録したスペースの API キーを読む
pub fn load(space: &str) -> Result<Credentials, String> {
    match secrets::read(&key_entry_name(space))? {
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
    secrets::write(&key_entry_name(&credentials.space), &credentials.api_key)?;
    tokens::delete(&credentials.space)?;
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
    tokens::delete(space)?;
    secrets::delete(&key_entry_name(space))
}

/// OAuth のログインで登録する。前に登録した API キーは残すが、このスペースでは OAuth を使う
pub fn save_oauth(space: &str, app: &OAuthApp, tokens: &Tokens) -> Result<(), String> {
    let _lock = SPACES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    tokens::save(space, app, tokens)?;
    let mut spaces = read_space_list()?;
    if add_to_list(&mut spaces, space) {
        write_space_list(&spaces)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_accepts_host_and_url() {
        assert_eq!(
            normalize("example.backlog.jp").unwrap(),
            "example.backlog.jp"
        );
        assert_eq!(
            normalize(" https://Example.backlog.com/dashboard ").unwrap(),
            "example.backlog.com"
        );
    }

    #[test]
    fn normalize_rejects_other_hosts() {
        assert!(normalize("example.com").is_err());
        assert!(normalize("evil.com/.backlog.jp").is_err());
        assert!(normalize(".backlog.jp").is_err());
        assert!(normalize("a.b.backlog.jp").is_err());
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
        for space in list().unwrap() {
            delete(&space).unwrap();
        }
        secrets::delete(KEYRING_SPACES).unwrap();

        save(&a).unwrap();
        save(&b).unwrap();
        assert_eq!(list().unwrap(), [a.space.clone(), b.space.clone()]);
        assert!(load(&b.space).unwrap() == b);

        // 同じスペースを登録し直すと、キーだけ置き換わり、一覧は増えない
        let a2 = Credentials {
            api_key: "KEY-A2".into(),
            ..a.clone()
        };
        save(&a2).unwrap();
        assert_eq!(list().unwrap().len(), 2);
        assert!(load(&a.space).unwrap() == a2);

        delete(&a.space).unwrap();
        assert_eq!(list().unwrap(), std::slice::from_ref(&b.space));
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
        let refresh_of_b = || secrets::read(&tokens::entry_name(&b.space)).unwrap();
        save_oauth(&b.space, &app, &tokens).unwrap();
        assert_eq!(list().unwrap(), std::slice::from_ref(&b.space));
        assert_eq!(refresh_of_b().as_deref(), Some("REFRESH-B"));
        assert!(tokens::load_app().unwrap() == Some(app.clone()));
        assert_eq!(
            tokens::access_token(&b.space, None).ok().unwrap(),
            "ACCESS-B"
        );

        // API キーで登録し直すと、OAuth のログインは消える
        save(&b).unwrap();
        assert!(refresh_of_b().is_none());

        // 片付け
        save_oauth(&b.space, &app, &tokens).unwrap();
        delete(&b.space).unwrap();
        assert!(refresh_of_b().is_none());
        secrets::delete(tokens::KEYRING_OAUTH_APP).unwrap();
        secrets::delete(KEYRING_SPACES).unwrap();
        assert!(secrets::read(&key_entry_name(&b.space)).unwrap().is_none());
    }
}
