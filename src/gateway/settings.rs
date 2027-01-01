//! 案件の設定の変更の依頼を受ける。
//!
//! エディタの登録と同じく、ここでは利用者に伝えるだけにし、承認はアプリの画面で受ける。
//! 扱うのはいまの案件に入っているものだけで、案件にないものは、名前も返さない。

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use async_channel::Sender;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::cases::{
    Answer, Case, Change, Item, Link, Outcome, ProjectLink, ProjectRef, Proposal, Purpose, RepoRef,
    ReportBasis, ShareLink, UsageEdit, Workflow,
};
use crate::github::rules::{self, RepoRules};
use crate::hidden::is_hidden;

/// メモの長さの上限（承認の画面で、全体を読める長さ）
const NOTE_MAX: usize = 200;

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Changes {
    links: Vec<LinkChange>,
    reports: Vec<ReportChange>,
    workflows: Vec<WorkflowChange>,
    usages: Vec<UsageChange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkChange {
    repo: String,
    backlog: Option<String>,
    share: Option<String>,
    linked: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Basis {
    Backlog,
    GithubIssues,
    Unset,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportChange {
    repo: String,
    basis: Basis,
    backlog: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowChange {
    repo: String,
    integration: Option<String>,
    target: Option<String>,
    method: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UsageChange {
    backlog: String,
    purposes: Option<Vec<Purpose>>,
    audience: Option<String>,
    note: Option<String>,
    /// 頼めないことを、はっきり伝えるために受け取る
    ai_write: Option<Value>,
}

/// 案件ごとの、最後に頼んだ変更案
pub(super) struct Asked {
    requests: Sender<Proposal>,
    last: Mutex<HashMap<u64, (Proposal, Vec<String>)>>,
}

impl Asked {
    pub(super) fn new(requests: Sender<Proposal>) -> Self {
        Self {
            requests,
            last: Mutex::default(),
        }
    }

    pub(super) fn propose(&self, case: &Case, changes: Changes) -> Result<String, String> {
        let read = |repo: &RepoRef, target: Option<&str>| rules::read(&repo.full_name, target);
        let (items, lines) = resolve(case, changes, read)?;
        if items.is_empty() {
            return Ok("どれも、いまの設定と同じです。頼むことはありません".into());
        }
        let proposal = Proposal::new(case.id, items);
        // 続けて頼まれても、画面に出るものと控えが食い違わないよう、まとめて行う
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        self.requests
            .send_blocking(proposal.clone())
            .map_err(|_| "変更の依頼を画面に出せませんでした")?;
        let reply = format!(
            "案件「{}」の設定の変更を、利用者に頼みました。まだ何も変わっていません。\
            利用者に、project-bridge の画面で前後を確かめ、反映するものを選ぶよう伝えてください（アプリを終えると、この依頼は消えます）。\
            利用者が答えたら、settings_proposal で結果を確かめられます\n{}",
            case.name,
            lines.join("\n")
        );
        last.insert(case.id, (proposal, lines));
        Ok(reply)
    }

    /// 最後に頼んだ変更案と、利用者の答え
    pub(super) fn describe(&self, case: &Case) -> String {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((proposal, lines)) = last.get(&case.id) else {
            return "この案件で頼んだ設定の変更はありません（アプリを終えると、頼んだものの記録も消えます）"
                .into();
        };
        let (head, answers) = match proposal.outcome() {
            Outcome::Waiting => (
                "利用者の承認を待っています。まだ何も変わっていません".into(),
                None,
            ),
            Outcome::Declined => (
                "利用者が、すべて断りました。何も変わっていません".into(),
                None,
            ),
            Outcome::Failed(reason) => (format!("反映できませんでした: {reason}"), None),
            Outcome::Answered(answers) => ("利用者が答えました".into(), Some(answers)),
        };
        let lines = lines.iter().enumerate().map(|(i, line)| {
            let answer = answers.as_ref().and_then(|answers| answers.get(i));
            let answer = match answer {
                None => "",
                Some(Answer::Applied) => "【反映した】",
                Some(Answer::NotChosen) => "【利用者が選ばなかった】",
                Some(Answer::Gone) => "【対象が案件から外れていて、反映できなかった】",
            };
            format!("{line}{answer}")
        });
        let lines: Vec<String> = lines.collect();
        format!("{head}（前後は、頼んだときのもの）\n{}", lines.join("\n"))
    }
}

/// 頼まれたものを案件の中のものに当てはめ、変わるものだけを、その説明と一緒に返す。
/// `read` は GitHub のルールを読む
fn resolve(
    case: &Case,
    changes: Changes,
    read: impl Fn(&RepoRef, Option<&str>) -> Result<RepoRules, String>,
) -> Result<(Vec<Item>, Vec<String>), String> {
    let plain = |change| Item { change, note: None };
    let mut items = Vec::new();
    for change in changes.links {
        let repo_id = find_repo(case, &change.repo)?.id;
        let link = match (&change.backlog, &change.share) {
            (Some(key), None) => Link::Project(ProjectLink::new(find_project(case, key)?, repo_id)),
            (None, Some(share)) => Link::Share(ShareLink {
                share: find_share(case, share)?.clone(),
                repo_id,
            }),
            _ => return Err("links には、backlog か share のどちらか片方を入れてください".into()),
        };
        items.push(plain(Change::Link {
            link,
            on: change.linked,
        }));
    }
    for change in changes.reports {
        let repo_id = find_repo(case, &change.repo)?.id;
        let basis = match (change.basis, &change.backlog) {
            (Basis::Backlog, Some(key)) => Some(ReportBasis::backlog(find_project(case, key)?)),
            (Basis::GithubIssues, None) => Some(ReportBasis::GithubIssues),
            (Basis::Unset, None) => None,
            _ => {
                return Err(
                    "reports の backlog は、basis が backlog のときに、そのときだけ入れてください"
                        .into(),
                );
            }
        };
        items.push(plain(Change::Report { repo_id, basis }));
    }
    for change in changes.workflows {
        let repo = find_repo(case, &change.repo)?;
        let old = case.workflow(repo.id);
        let workflow = Workflow {
            integration: pick(change.integration, "default", old.integration)?,
            target: match change.target.map(|target| target.trim().to_string()) {
                None => old.target.clone(),
                Some(target) if target.contains(is_hidden) => {
                    return Err("マージ先に、画面に出ない文字が入っています".into());
                }
                Some(target) => Some(target).filter(|target| !target.is_empty()),
            },
            method: pick(change.method, "default", old.method)?,
        };
        let note = if workflow == old {
            None
        } else {
            check_workflow(repo, &workflow, &read)?
        };
        items.push(Item {
            change: Change::Workflow {
                repo_id: repo.id,
                workflow,
            },
            note,
        });
    }
    for change in changes.usages {
        if change.ai_write.is_some() {
            return Err(
                "AI の書き込みの可否は頼めません。変えるなら、利用者が project-bridge の画面で決めます"
                    .into(),
            );
        }
        let project = find_project(case, &change.backlog)?;
        let mut push = |edit| {
            items.push(plain(Change::Usage {
                project: project.clone(),
                edit,
            }))
        };
        if let Some(mut purposes) = change.purposes {
            purposes.sort_by_key(|purpose| Purpose::ALL.iter().position(|p| p == purpose));
            purposes.dedup();
            push(UsageEdit::Purposes(purposes));
        }
        if change.audience.is_some() {
            push(UsageEdit::Audience(pick(change.audience, "unset", None)?));
        }
        if let Some(note) = change.note {
            push(UsageEdit::Note(check_note(&note)?));
        }
    }

    let mut kept = Vec::new();
    let mut lines = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let preview = item
            .change
            .preview(case)
            .ok_or("案件に入っていないものは変えられません")?;
        if let Some(other) = items[..i].iter().find(|o| o.change.conflicts(&item.change)) {
            let other = other.change.preview(case).map(|p| p.title);
            return Err(format!(
                "一緒には行えない変更があります（{}、{}）",
                other.unwrap_or_default(),
                preview.title
            ));
        }
        if preview.is_same() {
            continue;
        }
        let mut line = format!(
            "- {}: {} → {}",
            preview.title, preview.before, preview.after
        );
        for note in preview.also.iter().chain(&item.note) {
            line.push_str(&format!("（{note}）"));
        }
        lines.push(line);
        kept.push(item.clone());
    }
    Ok((kept, lines))
}

/// 運用が GitHub のルールに合うか。合わなければ断り、確かめられなければ、その旨を返す
fn check_workflow(
    repo: &RepoRef,
    workflow: &Workflow,
    read: impl Fn(&RepoRef, Option<&str>) -> Result<RepoRules, String>,
) -> Result<Option<String>, String> {
    let plan = match read(repo, workflow.target.as_deref()) {
        Ok(rules) => workflow.plan(&rules),
        Err(_) => {
            return Ok(Some(
                "GitHub のルールを読めず、合うかを確かめていません".into(),
            ));
        }
    };
    match plan {
        None => Ok(Some(
            "まだブランチがなく、GitHub のルールに合うかを確かめていません".into(),
        )),
        Some(plan) if plan.problems.is_empty() => Ok(None),
        Some(plan) => Err(format!(
            "{} の運用が、いまの GitHub のルールに合いません。{}",
            repo.full_name,
            plan.problems.join("、")
        )),
    }
}

/// 選ばれたもの。省かれていれば `old`、`reset` なら未設定
fn pick<T: DeserializeOwned>(
    value: Option<String>,
    reset: &str,
    old: Option<T>,
) -> Result<Option<T>, String> {
    match value {
        None => Ok(old),
        Some(value) if value == reset => Ok(None),
        Some(value) => serde_json::from_value(Value::String(value))
            .map(Some)
            .map_err(|e| format!("引数が正しくありません（{e}）")),
    }
}

fn check_note(note: &str) -> Result<String, String> {
    let note = note.trim();
    if note.chars().count() > NOTE_MAX {
        return Err(format!("メモは {NOTE_MAX} 文字までです"));
    }
    if note.contains(is_hidden) {
        return Err("メモは 1 行で書いてください。改行や、画面に出ない文字は使えません".into());
    }
    Ok(note.into())
}

fn find_repo<'a>(case: &'a Case, name: &str) -> Result<&'a RepoRef, String> {
    let mut repos = case.repos.iter();
    repos
        .find(|r| r.full_name.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| not_in_case("リポジトリ", name))
}

/// キーか、`スペース/キー` から探す
fn find_project<'a>(case: &'a Case, name: &str) -> Result<&'a ProjectRef, String> {
    let (space, key) = match name.trim().split_once('/') {
        Some((space, key)) => (Some(space), key),
        None => (None, name.trim()),
    };
    let found: Vec<&ProjectRef> = case
        .projects
        .iter()
        .filter(|p| p.key.eq_ignore_ascii_case(key))
        .filter(|p| space.is_none_or(|space| p.space.eq_ignore_ascii_case(space)))
        .collect();
    match found.as_slice() {
        [project] => Ok(project),
        [] => Err(not_in_case("Backlog のプロジェクト", name)),
        _ => Err(format!(
            "{name} というプロジェクトが、複数のスペースにあります。example.backlog.jp/{key} のように、スペースも書いてください"
        )),
    }
}

/// 場所か、変数名から探す
fn find_share<'a>(case: &'a Case, path: &str) -> Result<&'a String, String> {
    let mut shares = case.shares.iter();
    shares
        .find(|s| {
            let name = case.share_name(s);
            s.to_lowercase() == path.trim().to_lowercase()
                || name.is_some_and(|name| name.eq_ignore_ascii_case(path.trim()))
        })
        .ok_or_else(|| not_in_case("共有フォルダ", path))
}

fn not_in_case(what: &str, name: &str) -> String {
    format!(
        "{name} という{what}は、いまの案件に入っていません。案件に足すのは、利用者が project-bridge の画面で行います"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::{Cases, Usage};
    use crate::gateway::current::tests::{project, repo};
    use crate::github::rules::test_rules;

    fn case() -> Case {
        let mut cases = Cases::default();
        let id = cases.add("販売システム");
        cases.add_repo(id, repo(1, "example/app"));
        cases.add_project(id, project("example.backlog.jp", "SHOP"));
        cases.add_project(id, project("other.backlog.jp", "SHOP"));
        let usage = Usage {
            note: "前のメモ".into(),
            ..Usage::default()
        };
        cases.set_usage(id, &project("example.backlog.jp", "SHOP"), usage);
        cases.add_share(id, r"C:\共有");
        cases.get(id).unwrap().clone()
    }

    fn lines(arguments: Value) -> Result<Vec<String>, String> {
        let changes: Changes = crate::gateway::arguments(arguments)?;
        let rules = |_: &RepoRef, _: Option<&str>| {
            Ok(test_rules(
                &["merge", "squash"],
                &[
                    ("main", r#"[{"type":"pull_request","parameters":{}}]"#),
                    ("develop", "[]"),
                ],
            ))
        };
        resolve(&case(), changes, rules).map(|(items, lines)| {
            assert_eq!(items.len(), lines.len());
            lines
        })
    }

    #[test]
    fn finds_share_by_path_or_name() {
        let mut cases = Cases::default();
        let id = cases.add("販売システム");
        cases.add_share(id, r"C:\共有");
        cases.set_share_name(id, r"C:\共有", "DOCS_ROOT");
        let case = cases.get(id).unwrap();
        for name in [r"c:\共有", " docs_root "] {
            assert_eq!(find_share(case, name).unwrap(), r"C:\共有");
        }
        assert!(find_share(case, "OTHER").is_err());
    }

    #[test]
    fn resolves_names_in_the_case() {
        let found = lines(serde_json::json!({
            "links": [
                {"repo": "Example/App", "backlog": "example.backlog.jp/shop", "linked": true},
                {"repo": "example/app", "share": r"c:\共有", "linked": true},
                // いまと同じものは出さない
                {"repo": "example/app", "backlog": "other.backlog.jp/SHOP", "linked": false},
            ],
            "reports": [{"repo": "example/app", "basis": "github_issues"}],
            "workflows": [{"repo": "example/app", "target": "develop", "method": "squash"}],
            "usages": [{
                "backlog": "example.backlog.jp/SHOP",
                "purposes": ["customer", "task", "customer"],
                "audience": "partner",
                "note": "",
            }],
        }))
        .unwrap();
        assert_eq!(
            found,
            [
                "- つながり: Backlog の SHOP SHOP（example.backlog.jp） ─ example/app: なし → あり",
                "- つながり: 共有フォルダ C:\\共有 ─ example/app: なし → あり",
                "- 作業報告のもと: example/app: 未設定 → GitHub の Issue（この Issue を、タスク管理にも入れます）（公開リポジトリなら、Issue は誰でも読めます）",
                "- ブランチと PR の運用: example/app: PR を使う（既定） ／ マージ先: 既定のブランチ（既定） ／ マージの方法: 使えるもののうちマージコミットを優先（既定） → PR を使う（既定） ／ マージ先: develop ／ マージの方法: squash",
                "- 用途: Backlog の SHOP SHOP（example.backlog.jp）: 未設定 → 作業タスク、お客様連絡",
                "- 閲覧範囲: Backlog の SHOP SHOP（example.backlog.jp）: 未設定 → 協力会社",
                "- メモ: Backlog の SHOP SHOP（example.backlog.jp）: 前のメモ → 未設定",
            ]
        );
    }

    #[test]
    fn refuses_what_cannot_be_asked() {
        let shop = "example.backlog.jp/SHOP";
        for (arguments, reason) in [
            (
                serde_json::json!({"usages": [{"backlog": shop, "ai_write": true}]}),
                "AI の書き込みの可否は頼めません",
            ),
            (
                serde_json::json!({"usages": [{"backlog": "SHOP", "note": "x"}]}),
                "複数のスペース",
            ),
            (
                serde_json::json!({"usages": [{"backlog": shop, "note": "a\u{202e}b"}]}),
                "画面に出ない文字",
            ),
            (
                serde_json::json!({"usages": [{"backlog": shop, "audience": "everyone"}]}),
                "引数が正しくありません",
            ),
            (
                serde_json::json!({"reports": [{"repo": "example/other", "basis": "unset"}]}),
                "いまの案件に入っていません",
            ),
            (
                serde_json::json!({"workflows": [{"repo": "example/app", "integration": "direct"}]}),
                "GitHub のルールに合いません",
            ),
            (
                serde_json::json!({"workflows": [{"repo": "example/app", "method": "rebase"}]}),
                "GitHub のルールに合いません",
            ),
            (
                serde_json::json!({
                    "links": [{"repo": "example/app", "backlog": shop, "linked": false}],
                    "reports": [{"repo": "example/app", "basis": "backlog", "backlog": shop}],
                }),
                "一緒には行えない",
            ),
        ] {
            let error = lines(arguments.clone()).unwrap_err();
            assert!(error.contains(reason), "{arguments}: {error}");
        }
    }

    #[test]
    fn tells_when_rules_are_unknown_and_what_the_user_answered() {
        let (requests, received) = async_channel::unbounded();
        let asked = Asked::new(requests);
        let case = case();
        assert!(
            asked
                .describe(&case)
                .contains("頼んだ設定の変更はありません")
        );
        let changes = |value| crate::gateway::arguments::<Changes>(value).unwrap();
        let same =
            changes(serde_json::json!({"reports": [{"repo": "example/app", "basis": "unset"}]}));
        assert!(asked.propose(&case, same).unwrap().contains("同じ"));
        assert!(received.is_empty());

        let new = changes(serde_json::json!({
            "reports": [{"repo": "example/app", "basis": "github_issues"}],
            "usages": [{"backlog": "example.backlog.jp/SHOP", "note": "新しいメモ"}],
        }));
        asked.propose(&case, new).unwrap();
        assert!(asked.describe(&case).contains("承認を待っています"));
        let proposal = received.try_recv().unwrap();
        proposal.answer(Outcome::Answered(vec![Answer::Applied, Answer::NotChosen]));
        let text = asked.describe(&case);
        assert!(text.contains("読めます）【反映した】"), "{text}");
        assert!(
            text.contains("新しいメモ【利用者が選ばなかった】"),
            "{text}"
        );

        let workflow = changes(serde_json::json!({
            "workflows": [{"repo": "example/app", "target": "develop"}],
        }));
        let (items, _) = resolve(&case, workflow, |_, _| Err("つながらない".into())).unwrap();
        assert!(items[0].note.as_ref().unwrap().contains("確かめていません"));
    }
}
