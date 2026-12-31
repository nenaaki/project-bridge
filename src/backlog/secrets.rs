//! Windows の資格情報マネージャーでの、秘密情報の読み書き。

/// 資格情報マネージャーでの保存名
#[cfg(not(test))]
const SERVICE: &str = "project-bridge";

/// テストでは本物の登録を壊さないよう、別のサービス名を使う
#[cfg(test)]
const SERVICE: &str = "project-bridge-test";

fn entry(user: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, user).map_err(|e| e.to_string())
}

/// 資格情報を読む（なければ None）
pub fn read(user: &str) -> Result<Option<String>, String> {
    match entry(user)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("資格情報マネージャーを読めません（{e}）")),
    }
}

pub fn write(user: &str, value: &str) -> Result<(), String> {
    entry(user)?
        .set_password(value)
        .map_err(|e| format!("資格情報マネージャーに保存できません（{e}）"))
}

pub fn delete(user: &str) -> Result<(), String> {
    match entry(user)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("資格情報マネージャーから消せません（{e}）")),
    }
}
