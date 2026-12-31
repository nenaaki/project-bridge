//! Backlog の課題を読み、Claude に渡す文章にする（読み取りだけ）。

use std::fmt::Write;

use serde::Deserialize;

use crate::backlog;
use crate::cases::ProjectRef;

/// 「完了」の状態の ID（Backlog のどのプロジェクトでも同じ）
const STATUS_CLOSED: u64 = 4;
/// 課題の詳細の文字数の上限。Claude Code は 5 万文字を超える結果をファイルに逃がすので、それより小さくする
pub const DESCRIPTION_LIMIT: usize = 12_000;
/// コメント 1 件の文字数の上限
pub const COMMENT_LIMIT: usize = 1_500;
/// 取るコメントの数
pub const COMMENT_COUNT: usize = 20;

/// 一覧の絞り込み
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ListOptions {
    keyword: Option<String>,
    status: StatusFilter,
    assigned_to_me: bool,
    limit: Option<u32>,
    offset: u32,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusFilter {
    /// 完了以外
    #[default]
    Open,
    All,
}

#[derive(Debug, Deserialize)]
struct Named {
    id: u64,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issue {
    project_id: u64,
    issue_key: String,
    summary: String,
    description: Option<String>,
    issue_type: Option<Named>,
    status: Named,
    priority: Option<Named>,
    assignee: Option<Named>,
    due_date: Option<String>,
    #[serde(default)]
    category: Vec<Named>,
    #[serde(default)]
    milestone: Vec<Named>,
    created: String,
    updated: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    /// 状態を変えただけのときなどは空
    content: Option<String>,
    created_user: Option<Named>,
    created: String,
}

#[derive(Debug, Deserialize)]
struct Count {
    count: u64,
}

/// 課題の一覧（更新の新しい順）
pub fn list(project: &ProjectRef, options: &ListOptions) -> Result<String, String> {
    let space = &project.space;
    let mut filter = vec![("projectId[]", project.id.to_string())];
    if options.status == StatusFilter::Open {
        // 状態はプロジェクトごとに増やせるので、完了以外を調べてから絞り込む
        let path = format!("/api/v2/projects/{}/statuses", project.id);
        let statuses: Vec<Named> = backlog::get_json(space, &path, &[])?;
        filter.extend(
            statuses
                .iter()
                .filter(|s| s.id != STATUS_CLOSED)
                .map(|s| ("statusId[]", s.id.to_string())),
        );
    }
    if options.assigned_to_me {
        let me: Named = backlog::get_json(space, backlog::MYSELF, &[])?;
        filter.push(("assigneeId[]", me.id.to_string()));
    }
    if let Some(keyword) = options.keyword.as_deref().map(str::trim)
        && !keyword.is_empty()
    {
        filter.push(("keyword", keyword.to_string()));
    }
    let total: Count = backlog::get_json(space, "/api/v2/issues/count", &filter)?;

    filter.extend([
        ("sort", "updated".to_string()),
        ("order", "desc".to_string()),
        (
            "count",
            options.limit.unwrap_or(20).clamp(1, 100).to_string(),
        ),
        ("offset", options.offset.to_string()),
    ]);
    let issues: Vec<Issue> = backlog::get_json(space, "/api/v2/issues", &filter)?;
    Ok(format_list(project, &issues, total.count, options.offset))
}

/// 状態ごとの課題の数・期限切れの数・最後に更新された課題
pub fn summary(project: &ProjectRef) -> Result<String, String> {
    let space = &project.space;
    let project_id = ("projectId[]", project.id.to_string());
    let count = |filter: Vec<(&str, String)>| -> Result<u64, String> {
        let mut query = vec![project_id.clone()];
        query.extend(filter);
        backlog::get_json::<Count>(space, "/api/v2/issues/count", &query).map(|c| c.count)
    };

    let path = format!("/api/v2/projects/{}/statuses", project.id);
    let statuses: Vec<Named> = backlog::get_json(space, &path, &[])?;
    let mut counts = Vec::new();
    for status in &statuses {
        let number = count(vec![("statusId[]", status.id.to_string())])?;
        counts.push(format!("{} {number}", status.name));
    }

    // 期限が今日のものは、まだ期限切れではない
    let mut overdue: Vec<(&str, String)> = statuses
        .iter()
        .filter(|s| s.id != STATUS_CLOSED)
        .map(|s| ("statusId[]", s.id.to_string()))
        .collect();
    overdue.push(("dueDateUntil", yesterday()));
    let overdue = count(overdue)?;

    let latest: Vec<Issue> = backlog::get_json(
        space,
        "/api/v2/issues",
        &[
            project_id.clone(),
            ("sort", "updated".to_string()),
            ("order", "desc".to_string()),
            ("count", "1".to_string()),
        ],
    )?;
    let latest = latest.first().map_or("なし".to_string(), |issue| {
        format!("{}（{}）", date(&issue.updated), issue.issue_key)
    });
    Ok(format!(
        "{} {}\n状態ごとの課題数: {}\n期限切れ（完了以外）: {overdue}\n最後に更新された課題: {latest}",
        project.key,
        project.name,
        counts.join("、"),
    ))
}

/// この PC の日付での昨日（`2026-01-02` の形）
fn yesterday() -> String {
    let mut now = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: now は書き込める有効な領域
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now) };
    previous_day(now.wYear.into(), now.wMonth.into(), now.wDay.into())
}

fn previous_day(year: u32, month: u32, day: u32) -> String {
    let (year, month, day) = match (month, day) {
        (1, 1) => (year - 1, 12, 31),
        (_, 1) => {
            let leap =
                year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
            let last = match month - 1 {
                2 if leap => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            (year, month - 1, last)
        }
        _ => (year, month, day - 1),
    };
    format!("{year:04}-{month:02}-{day:02}")
}

/// 課題 1 件の詳細とコメント
pub fn detail(project: &ProjectRef, key: &str) -> Result<String, String> {
    let key = key.trim().to_ascii_uppercase();
    if !valid_key(&key) {
        return Err("課題キーは PROJ-123 の形で指定してください".into());
    }
    let path = format!("/api/v2/issues/{key}");
    let issue: Issue = backlog::get_json(&project.space, &path, &[])?;
    // 関連付けていないプロジェクトの課題は、読めても渡さない
    if issue.project_id != project.id {
        return Err(format!(
            "{key} は、いまのプロジェクト（{} {}）の課題ではありません",
            project.key, project.name
        ));
    }
    let comments: Vec<Comment> = backlog::get_json(
        &project.space,
        &format!("{path}/comments"),
        &[
            ("count", COMMENT_COUNT.to_string()),
            ("order", "desc".to_string()),
        ],
    )?;
    Ok(format_detail(project, &issue, &comments))
}

/// 課題キーの形か（URL に入れるので、ほかの文字は通さない）
fn valid_key(key: &str) -> bool {
    key.rsplit_once('-').is_some_and(|(project, number)| {
        !project.is_empty()
            && project
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

fn issue_url(project: &ProjectRef, issue: &Issue) -> String {
    format!("https://{}/view/{}", project.space, issue.issue_key)
}

fn name(value: &Option<Named>) -> &str {
    value.as_ref().map_or("なし", |v| v.name.as_str())
}

/// `2026-01-02T03:04:05Z` の日付の部分
pub fn date(text: &str) -> &str {
    text.get(..10).unwrap_or(text)
}

fn due(issue: &Issue) -> &str {
    issue.due_date.as_deref().map_or("なし", date)
}

/// 長い本文を切り、切ったことと、続きを見られるところ（`service`）を書き添える
pub fn shorten(text: &str, limit: usize, service: &str) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!(
            "{}\n…（長いので {limit} 文字で切りました。続きは {service} で見られます）",
            &text[..end]
        ),
        None => text.to_string(),
    }
}

fn format_list(project: &ProjectRef, issues: &[Issue], total: u64, offset: u32) -> String {
    let mut text = format!(
        "{} {}（{}）の課題: 全 {total} 件",
        project.key, project.name, project.space
    );
    let usage = project.usage.describe();
    if issues.is_empty() {
        let _ = write!(text, "\n{usage}");
        text.push_str("\n表示する課題はありません");
        return text;
    }
    let first = u64::from(offset) + 1;
    let last = u64::from(offset) + issues.len() as u64;
    let _ = write!(
        text,
        "のうち {first}〜{last} 件目（更新の新しい順）\n{usage}"
    );
    for issue in issues {
        let _ = write!(
            text,
            "\n- {} [{}] {}（担当: {}、優先度: {}、期限: {}、更新: {}）",
            issue.issue_key,
            issue.status.name,
            issue.summary,
            name(&issue.assignee),
            name(&issue.priority),
            due(issue),
            date(&issue.updated),
        );
    }
    if last < total {
        let _ = write!(text, "\n続きは offset={last} で見られます");
    }
    text
}

fn format_detail(project: &ProjectRef, issue: &Issue, comments: &[Comment]) -> String {
    let names = |values: &[Named]| {
        if values.is_empty() {
            "なし".to_string()
        } else {
            let names: Vec<&str> = values.iter().map(|v| v.name.as_str()).collect();
            names.join("、")
        }
    };
    let mut text = format!(
        "{} {}\n{}\nプロジェクトの{}\n状態: {}\n種別: {}\n担当: {}\n優先度: {}\n期限: {}\nカテゴリー: {}\nマイルストーン: {}\n登録: {}\n更新: {}\n\n## 詳細\n",
        issue.issue_key,
        issue.summary,
        issue_url(project, issue),
        project.usage.describe(),
        issue.status.name,
        name(&issue.issue_type),
        name(&issue.assignee),
        name(&issue.priority),
        due(issue),
        names(&issue.category),
        names(&issue.milestone),
        date(&issue.created),
        date(&issue.updated),
    );
    let description = issue.description.as_deref().unwrap_or("").trim();
    text.push_str(&if description.is_empty() {
        "（なし）".to_string()
    } else {
        shorten(description, DESCRIPTION_LIMIT, "Backlog")
    });

    text.push_str("\n\n## コメント（新しい順）");
    let mut any = false;
    for comment in comments {
        let Some(content) = comment.content.as_deref().map(str::trim) else {
            continue;
        };
        if content.is_empty() {
            continue;
        }
        any = true;
        let _ = write!(
            text,
            "\n### {} {}\n{}",
            comment.created,
            name(&comment.created_user),
            shorten(content, COMMENT_LIMIT, "Backlog")
        );
    }
    if !any {
        text.push_str("\n（なし）");
    }
    if comments.len() == COMMENT_COUNT {
        let _ = write!(
            text,
            "\n\n（新しい {COMMENT_COUNT} 件までを調べました。古いものは Backlog で見られます）"
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> ProjectRef {
        ProjectRef {
            space: "example.backlog.jp".into(),
            id: 10,
            key: "APP".into(),
            name: "アプリ".into(),
            usage: Default::default(),
        }
    }

    fn issue() -> Issue {
        serde_json::from_str(
            r#"{"id":1,"projectId":10,"issueKey":"APP-1","keyId":1,"summary":"直す",
                "description":"本文","issueType":{"id":2,"name":"バグ"},
                "status":{"id":1,"name":"未対応"},"priority":{"id":3,"name":"中"},
                "assignee":null,"dueDate":"2026-02-03T00:00:00Z","category":[],
                "milestone":[{"id":5,"name":"v1"}],
                "created":"2026-01-01T00:00:00Z","updated":"2026-01-02T00:00:00Z"}"#,
        )
        .unwrap()
    }

    #[test]
    fn finds_previous_day() {
        assert_eq!(previous_day(2026, 12, 30), "2026-12-29");
        assert_eq!(previous_day(2027, 1, 1), "2026-12-31");
        assert_eq!(previous_day(2026, 3, 1), "2026-02-28");
        assert_eq!(previous_day(2028, 3, 1), "2028-02-29");
        assert_eq!(previous_day(2026, 5, 1), "2026-04-30");
    }

    #[test]
    fn accepts_only_issue_keys() {
        assert!(valid_key("APP-1"));
        assert!(valid_key("MY_APP2-123"));
        for key in ["APP", "APP-", "-1", "APP-1/comments", "../users", "APP-1?x"] {
            assert!(!valid_key(key), "{key}");
        }
    }

    #[test]
    fn list_shows_range_and_next_offset() {
        let text = format_list(&project(), &[issue()], 3, 1);
        assert!(text.contains("全 3 件のうち 2〜2 件目"));
        assert!(text.contains(
            "- APP-1 [未対応] 直す（担当: なし、優先度: 中、期限: 2026-02-03、更新: 2026-01-02）"
        ));
        assert!(
            text.contains("\n用途: 未設定 ／ 閲覧範囲: 未設定 ／ AI の書き込み: 未設定\n- APP-1")
        );
        assert!(format_list(&project(), &[], 0, 0).contains("用途: 未設定"));
        assert!(text.contains("offset=2"));
        assert!(!format_list(&project(), &[issue()], 1, 0).contains("offset="));
    }

    #[test]
    fn detail_skips_empty_comments() {
        let comments: Vec<Comment> = serde_json::from_str(
            r#"[{"id":1,"content":null,"createdUser":{"id":1,"name":"A"},"created":"2026-01-02T00:00:00Z"},
                {"id":2,"content":"見ました","createdUser":{"id":2,"name":"B"},"created":"2026-01-01T00:00:00Z"}]"#,
        )
        .unwrap();
        let text = format_detail(&project(), &issue(), &comments);
        assert!(text.contains("https://example.backlog.jp/view/APP-1"));
        assert!(text.contains("\nプロジェクトの用途: 未設定"));
        assert!(text.contains("マイルストーン: v1"));
        assert!(text.contains("B\n見ました"));
        assert!(!text.contains(" A\n"));
        assert!(format_detail(&project(), &issue(), &[]).ends_with("（なし）"));
    }

    #[test]
    fn shortens_by_characters() {
        assert_eq!(shorten("あいう", 3, "Backlog"), "あいう");
        assert!(shorten("あいうえ", 3, "Backlog").starts_with("あいう\n…"));
    }

    #[test]
    fn rejects_unknown_options() {
        let parse = |json: &str| serde_json::from_str::<ListOptions>(json);
        assert!(parse("{}").is_ok());
        assert!(parse(r#"{"status":"all","limit":5}"#).is_ok());
        assert!(parse(r#"{"status":"closed"}"#).is_err());
        assert!(parse(r#"{"projectId":1}"#).is_err());
    }
}
