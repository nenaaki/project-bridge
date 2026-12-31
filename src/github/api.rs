//! GitHub への問い合わせ（gh を通す）。
//!
//! **読み取り専用。** 送るのは GET と、GraphQL の query だけ。ルールや Issue を書き換える処理は作らない。

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::cli;

/// 料金プランのために、ルールセットもブランチ保護も使えないとき
pub const PLAN_LIMIT: &str = "GitHub のいまの料金プランでは、非公開リポジトリでこの機能を使えない";

#[derive(Deserialize)]
struct Response<T> {
    data: T,
}

#[derive(Deserialize)]
struct Data<T> {
    /// 見つからないか、見る権限がなければ null
    repository: Option<T>,
}

/// gh を呼び、標準出力を返す。`get`・`get_one`・`query` のほかから呼ばない
fn gh(args: &[&str]) -> Result<String, String> {
    let output = cli::run("gh", args).map_err(|e| e.message("gh"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(explain(stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// 意味のわかりにくいエラーを言い換える
fn explain(error: &str) -> String {
    if error.contains("Upgrade to GitHub") {
        return PLAN_LIMIT.into();
    }
    error.to_string()
}

/// REST の一覧を GET で読む
pub fn get<T: DeserializeOwned>(path: &str) -> Result<Vec<T>, String> {
    let output = gh(&[
        "api",
        "--method",
        "GET",
        "--paginate",
        path,
        "-f",
        "per_page=100",
    ])?;
    parse_pages(&output)
}

/// REST の応答 1 つを GET で読む
pub fn get_one<T: DeserializeOwned>(path: &str, params: &[(&str, &str)]) -> Result<T, String> {
    let mut args = vec![
        "api".to_string(),
        "--method".into(),
        "GET".into(),
        path.into(),
    ];
    for (name, value) in params {
        args.extend(["-f".to_string(), format!("{name}={value}")]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    serde_json::from_str(&gh(&args)?).map_err(|e| format!("応答を読めません（{e}）"))
}

/// リポジトリの ID（名前が変わっていれば、GitHub が新しいほうへ案内する）
pub fn repo_id(full_name: &str) -> Result<u64, String> {
    #[derive(Deserialize)]
    struct Repo {
        id: u64,
    }
    get_one::<Repo>(&format!("repos/{full_name}"), &[]).map(|repo| repo.id)
}

/// `gh api --paginate` の出力（ページごとの配列が続けて並ぶ）を読む
pub fn parse_pages<T: DeserializeOwned>(output: &str) -> Result<Vec<T>, String> {
    let mut items = Vec::new();
    for page in serde_json::Deserializer::from_str(output).into_iter::<Vec<T>>() {
        items.extend(page.map_err(|e| format!("応答を読めません（{e}）"))?);
    }
    Ok(items)
}

/// GraphQL の query を送り、`repository` の中身を返す
pub fn query<T: DeserializeOwned>(text: &str, variables: &[(&str, &str)]) -> Result<T, String> {
    if !text.starts_with("query(") {
        return Err("読み取り以外の問い合わせはしません".into());
    }
    let mut args = vec!["api".to_string(), "graphql".into()];
    let text = [("query", text)];
    for (name, value) in text.iter().chain(variables) {
        args.extend(["-f".to_string(), format!("{name}={value}")]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    parse_repository(&gh(&args)?)
}

pub fn parse_repository<T: DeserializeOwned>(output: &str) -> Result<T, String> {
    serde_json::from_str::<Response<Data<T>>>(output)
        .map_err(|e| format!("応答を読めません（{e}）"))?
        .data
        .repository
        .ok_or_else(|| "リポジトリが見つかりません".into())
}

/// URL のパスの 1 区切りに入れられるようにする（ブランチの名前には / などが入る）
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_reads() {
        assert!(query::<serde_json::Value>("mutation{x}", &[]).is_err());
        // gh を呼ぶのは get・get_one・query だけで、どれも書き込みのメソッドを指定しない
        let source = include_str!("api.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("cli::run(").count(), 1);
        assert_eq!(code.matches("gh(&").count(), 3);
        assert_eq!(code.matches("\"--method\"").count(), 2);
        assert_eq!(code.matches("\"GET\"").count(), 2);
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            assert!(!code.contains(&format!("\"{method}\"")));
        }
    }

    #[test]
    fn explains_plan_limit() {
        let error = "gh: Upgrade to GitHub Pro or make this repository public to enable this feature. (HTTP 403)";
        assert!(explain(error).contains("料金プラン"));
        assert_eq!(
            explain("gh: Not Found (HTTP 404)"),
            "gh: Not Found (HTTP 404)"
        );
    }

    #[test]
    fn encodes_branch_names() {
        assert_eq!(encode("feature/日 1"), "feature%2F%E6%97%A5%201");
        assert_eq!(encode("v1.0_a-b"), "v1.0_a-b");
    }
}
