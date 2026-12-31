//! GitHub の Issue を読み、Claude に渡す文章にする（読み取りだけ）。
//!
//! 公開リポジトリの Issue は、誰でも書ける。書いた人が共同作業者と確かめられないものには、その旨を添える。

use std::fmt::Write;

use serde::Deserialize;

use crate::backlog_issues::{
    COMMENT_COUNT, COMMENT_LIMIT, DESCRIPTION_LIMIT, StatusFilter, date, shorten,
};
use crate::github_api::{get_one, query};

const FACTS_QUERY: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){\
nameWithOwner hasIssuesEnabled visibility issues(states:OPEN){totalCount}}}";

/// Issue 1 件。番号は `NUMBER` を数字に置き換えて入れる（gh で数の変数を渡すと、形の確かめ方が変わるため）。
/// コメントの数は `COMMENT_COUNT` と合わせる
const DETAIL_QUERY: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){\
visibility issue(number:NUMBER){number title url state stateReason body createdAt updatedAt authorAssociation \
author{login} issueType{name} milestone{title dueOn} labels(first:50){nodes{name}} assignees(first:20){nodes{login}} \
comments(last:20){totalCount nodes{body createdAt authorAssociation isMinimized author{login}}}}}}";

/// 一覧の絞り込み
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ListOptions {
    keyword: Option<String>,
    status: StatusFilter,
    assigned_to_me: bool,
    limit: Option<u32>,
    page: Option<u32>,
}

/// リポジトリの Issue の事実
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "RawFacts")]
pub struct IssueFacts {
    /// いまのリポジトリの名前（登録したあとに変わっていることがある）
    full_name: String,
    /// 未完了の数。Issue が無効なら None
    pub open: Option<u64>,
    /// 公開リポジトリか（誰でも読めて、制限していなければ誰でも書ける）
    pub public: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFacts {
    name_with_owner: String,
    has_issues_enabled: bool,
    visibility: String,
    issues: Count,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: u64,
}

impl From<RawFacts> for IssueFacts {
    fn from(raw: RawFacts) -> Self {
        Self {
            full_name: raw.name_with_owner,
            open: raw.has_issues_enabled.then_some(raw.issues.total_count),
            public: raw.visibility == PUBLIC,
        }
    }
}

const PUBLIC: &str = "PUBLIC";
const PUBLIC_NOTE: &str = "公開リポジトリなので、誰でも読める。部外者が書いたものもありうる";

impl IssueFacts {
    pub fn describe(&self) -> String {
        let open = self.open.map_or_else(
            || "Issue が無効になっている".to_string(),
            |count| format!("未完了 {count} 件"),
        );
        if self.public {
            format!("{open}（{PUBLIC_NOTE}）")
        } else {
            open
        }
    }
}

fn split(full_name: &str) -> Result<(&str, &str), String> {
    full_name
        .split_once('/')
        .ok_or_else(|| "リポジトリの名前が正しくありません".into())
}

/// Issue の数などを読む（UI スレッドでは呼ばない）
pub fn facts(full_name: &str) -> Result<IssueFacts, String> {
    let (owner, name) = split(full_name)?;
    query(FACTS_QUERY, &[("owner", owner), ("name", name)])
}

#[derive(Deserialize)]
struct Found {
    total_count: u64,
    items: Vec<Listed>,
}

/// 検索で見つかった Issue（REST）
#[derive(Deserialize)]
struct Listed {
    number: u64,
    title: String,
    state: String,
    state_reason: Option<String>,
    repository_url: String,
    author_association: String,
    updated_at: String,
    comments: u64,
    user: Option<Login>,
    #[serde(default)]
    labels: Vec<Named>,
    #[serde(default)]
    assignees: Vec<Login>,
    milestone: Option<Milestone>,
}

#[derive(Deserialize)]
struct Login {
    login: String,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Milestone {
    title: String,
    /// GraphQL のときだけ読む
    due_on: Option<String>,
}

/// Issue の一覧（更新の新しい順）
pub fn list(full_name: &str, options: &ListOptions) -> Result<String, String> {
    let facts = facts(full_name)?;
    if facts.open.is_none() {
        return Err("Issue が無効になっています".into());
    }
    let limit = options.limit.unwrap_or(20).clamp(1, 100);
    let page = options.page.unwrap_or(1).max(1);
    let mut found: Found = get_one(
        "search/issues",
        &[
            ("q", &search_words(&facts.full_name, options)),
            ("sort", "updated"),
            ("order", "desc"),
            ("per_page", &limit.to_string()),
            ("page", &page.to_string()),
        ],
    )?;
    // 案件に入っていないリポジトリのものは、見つかっても渡さない
    found
        .items
        .retain(|issue| in_repo(&issue.repository_url, &facts.full_name));
    Ok(format_list(&facts, &found, limit, page))
}

/// 検索の条件。`keyword` は引用符で囲み、`repo:` のような指定として働かないようにする
fn search_words(full_name: &str, options: &ListOptions) -> String {
    let mut words = format!("repo:{full_name} is:issue");
    if options.status == StatusFilter::Open {
        words.push_str(" is:open");
    }
    if options.assigned_to_me {
        words.push_str(" assignee:@me");
    }
    let keyword = options.keyword.as_deref().unwrap_or_default();
    for word in keyword.replace(['"', '\\'], " ").split_whitespace() {
        let _ = write!(words, " \"{word}\"");
    }
    words
}

fn in_repo(repository_url: &str, full_name: &str) -> bool {
    let mut parts = repository_url.rsplit('/');
    let (name, owner) = (parts.next(), parts.next());
    matches!((owner, name), (Some(owner), Some(name))
        if format!("{owner}/{name}").eq_ignore_ascii_case(full_name))
}

/// 状態を日本語にする（REST は小文字、GraphQL は大文字で返す）
fn state(state: &str, reason: Option<&str>) -> &'static str {
    if state.eq_ignore_ascii_case("open") {
        return "未完了";
    }
    match reason.map(str::to_ascii_lowercase).as_deref() {
        Some("not_planned") => "対応しない",
        Some("duplicate") => "重複",
        _ => "完了",
    }
}

/// 書いた人。公開リポジトリで共同作業者と確かめられなければ、その旨を添える
fn author(user: &Option<Login>, association: &str, public: bool) -> String {
    let name = user.as_ref().map_or("（退会した人）", |u| u.login.as_str());
    if public && !matches!(association, "OWNER" | "MEMBER" | "COLLABORATOR") {
        format!("{name}〔共同作業者と確かめられない〕")
    } else {
        name.to_string()
    }
}

fn join<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let values: Vec<&str> = values.collect();
    if values.is_empty() {
        "なし".into()
    } else {
        values.join("、")
    }
}

fn format_list(facts: &IssueFacts, found: &Found, limit: u32, page: u32) -> String {
    let total = found.total_count;
    let mut text = format!("{} の Issue: 全 {total} 件", facts.full_name);
    if !found.items.is_empty() {
        let _ = write!(
            text,
            "のうち {page} ページ目の {} 件（更新の新しい順）",
            found.items.len()
        );
    }
    if facts.public {
        let _ = write!(text, "\n{PUBLIC_NOTE}");
    }
    if found.items.is_empty() {
        text.push_str("\n表示する Issue はありません");
        return text;
    }
    for issue in &found.items {
        let _ = write!(
            text,
            "\n- #{} [{}] {}（担当: {}、ラベル: {}、マイルストーン: {}、コメント: {}、書いた人: {}、更新: {}）",
            issue.number,
            state(&issue.state, issue.state_reason.as_deref()),
            issue.title,
            join(issue.assignees.iter().map(|a| a.login.as_str())),
            join(issue.labels.iter().map(|l| l.name.as_str())),
            issue.milestone.as_ref().map_or("なし", |m| &m.title),
            issue.comments,
            author(&issue.user, &issue.author_association, facts.public),
            date(&issue.updated_at),
        );
    }
    // 検索で見られるのは 1000 件まで
    let shown = u64::from(limit) * u64::from(page);
    if shown < total.min(1000) {
        let _ = write!(text, "\n続きは page={} で見られます", page + 1);
    }
    text
}

#[derive(Deserialize)]
struct RawDetail {
    visibility: String,
    issue: Option<Detail>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    number: u64,
    title: String,
    url: String,
    state: String,
    state_reason: Option<String>,
    body: String,
    created_at: String,
    updated_at: String,
    author_association: String,
    author: Option<Login>,
    issue_type: Option<Named>,
    milestone: Option<Milestone>,
    labels: Option<Nodes<Named>>,
    assignees: Nodes<Login>,
    comments: Comments,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comments {
    total_count: u64,
    /// 古い順
    nodes: Vec<Comment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    body: String,
    created_at: String,
    author_association: String,
    is_minimized: bool,
    author: Option<Login>,
}

/// Issue 1 件の詳細と新しいコメント
pub fn detail(full_name: &str, number: u64) -> Result<String, String> {
    let (owner, name) = split(full_name)?;
    let missing = || {
        format!(
            "{full_name} に #{number} の Issue はありません（PR の番号なら、Issue としては読めません）"
        )
    };
    let text = DETAIL_QUERY.replace("NUMBER", &number.to_string());
    let raw: RawDetail = query(&text, &[("owner", owner), ("name", name)]).map_err(|e| {
        if e.contains("Could not resolve to an Issue") {
            missing()
        } else {
            e
        }
    })?;
    let issue = raw.issue.ok_or_else(missing)?;
    Ok(format_detail(full_name, &issue, raw.visibility == PUBLIC))
}

fn format_detail(full_name: &str, issue: &Detail, public: bool) -> String {
    let milestone = issue.milestone.as_ref().map_or_else(
        || "なし".to_string(),
        |m| match &m.due_on {
            Some(due) => format!("{}（期限: {}）", m.title, date(due)),
            None => m.title.clone(),
        },
    );
    let labels = issue.labels.iter().flat_map(|l| &l.nodes);
    let mut text = format!(
        "{full_name} #{} {}\n{}\n状態: {}\n種別: {}\n担当: {}\nラベル: {}\nマイルストーン: {milestone}\n書いた人: {}\n登録: {}\n更新: {}",
        issue.number,
        issue.title,
        issue.url,
        state(&issue.state, issue.state_reason.as_deref()),
        issue.issue_type.as_ref().map_or("なし", |t| &t.name),
        join(issue.assignees.nodes.iter().map(|a| a.login.as_str())),
        join(labels.map(|l| l.name.as_str())),
        author(&issue.author, &issue.author_association, public),
        date(&issue.created_at),
        date(&issue.updated_at),
    );
    if public {
        let _ = write!(text, "\n{PUBLIC_NOTE}");
    }
    let body = issue.body.trim();
    let _ = write!(
        text,
        "\n\n## 詳細\n{}\n\n## コメント（新しい順）",
        if body.is_empty() {
            "（なし）".to_string()
        } else {
            shorten(body, DESCRIPTION_LIMIT, "GitHub")
        }
    );
    if issue.comments.nodes.is_empty() {
        text.push_str("\n（なし）");
    }
    for comment in issue.comments.nodes.iter().rev() {
        let body = if comment.is_minimized {
            "（GitHub で非表示にされたコメント）".to_string()
        } else {
            shorten(comment.body.trim(), COMMENT_LIMIT, "GitHub")
        };
        let _ = write!(
            text,
            "\n### {} {}\n{body}",
            comment.created_at,
            author(&comment.author, &comment.author_association, public),
        );
    }
    if issue.comments.total_count > issue.comments.nodes.len() as u64 {
        let _ = write!(
            text,
            "\n\n（全 {} 件のうち、新しい {COMMENT_COUNT} 件までです。古いものは GitHub で見られます）",
            issue.comments.total_count
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::github_api::parse_repository;

    fn facts_of(enabled: bool, visibility: &str) -> IssueFacts {
        let body = json!({"data": {"repository": {
            "nameWithOwner": "example/app", "hasIssuesEnabled": enabled,
            "visibility": visibility, "issues": {"totalCount": 3},
        }}});
        parse_repository(&body.to_string()).unwrap()
    }

    #[test]
    fn reads_facts() {
        assert_eq!(facts_of(true, "PRIVATE").describe(), "未完了 3 件");
        assert!(facts_of(true, "PUBLIC").describe().contains("誰でも読める"));
        assert_eq!(
            facts_of(false, "INTERNAL").describe(),
            "Issue が無効になっている"
        );
    }

    #[test]
    fn keyword_cannot_change_the_search() {
        let options = |json: serde_json::Value| serde_json::from_value::<ListOptions>(json);
        let words = |json| search_words("example/app", &options(json).unwrap());
        assert_eq!(words(json!({})), "repo:example/app is:issue is:open");
        assert_eq!(
            words(json!({"keyword": "a\" repo:other/secret", "status": "all"})),
            "repo:example/app is:issue \"a\" \"repo:other/secret\""
        );
        assert!(words(json!({"assigned_to_me": true})).ends_with("assignee:@me"));
        assert!(options(json!({"repo": "other/secret"})).is_err());
        assert!(in_repo(
            "https://api.github.com/repos/Example/App",
            "example/app"
        ));
        assert!(!in_repo(
            "https://api.github.com/repos/other/app",
            "example/app"
        ));
    }

    #[test]
    fn lists_issues() {
        let found: Found = serde_json::from_value(json!({"total_count": 3, "items": [
            {"number": 7, "title": "直す", "state": "open", "state_reason": null, "comments": 2,
             "repository_url": "https://api.github.com/repos/example/app",
             "author_association": "NONE", "updated_at": "2026-01-02T00:00:00Z",
             "user": {"login": "guest"}, "labels": [{"name": "bug"}], "assignees": [],
             "milestone": {"title": "v1"}},
        ]}))
        .unwrap();
        let text = format_list(&facts_of(true, "PUBLIC"), &found, 1, 2);
        assert!(text.starts_with("example/app の Issue: 全 3 件のうち 2 ページ目の 1 件"));
        assert!(text.contains("\n- #7 [未完了] 直す（担当: なし、ラベル: bug、マイルストーン: v1、コメント: 2、書いた人: guest〔共同作業者と確かめられない〕、更新: 2026-01-02）"));
        assert!(text.ends_with("page=3 で見られます"));
        // 非公開なら、入れるのは招いた人だけなので添えない
        let text = format_list(&facts_of(true, "PRIVATE"), &found, 1, 3);
        assert!(text.contains("書いた人: guest、"));
        assert!(!text.contains("page="));
    }

    #[test]
    fn details_show_new_comments_first() {
        let comment = |body: &str, hidden: bool| {
            json!({"body": body, "createdAt": "2026-01-03T00:00:00Z", "isMinimized": hidden,
                "authorAssociation": "MEMBER", "author": {"login": "dev"}})
        };
        let issue: Detail = serde_json::from_value(json!({
            "number": 7, "title": "直す", "url": "https://github.com/example/app/issues/7",
            "state": "CLOSED", "stateReason": "NOT_PLANNED", "body": "", "author": null,
            "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-02T00:00:00Z",
            "authorAssociation": "OWNER", "issueType": null, "labels": null,
            "milestone": {"title": "v1", "dueOn": "2026-02-01T00:00:00Z"},
            "assignees": {"nodes": [{"login": "dev"}]},
            "comments": {"totalCount": 30, "nodes": [
                comment("古い", false), comment("新しい", false), comment("荒らし", true)]},
        }))
        .unwrap();
        let text = format_detail("example/app", &issue, true);
        assert!(text.contains("状態: 対応しない"));
        assert!(text.contains("マイルストーン: v1（期限: 2026-02-01）"));
        assert!(text.contains("## 詳細\n（なし）"));
        assert!(text.find("新しい\n").unwrap() < text.find("古い").unwrap());
        assert!(!text.contains("荒らし"));
        assert!(text.contains("全 30 件"));
    }
}
