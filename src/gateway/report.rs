//! いまの案件と、その状態を、Claude に渡す文章にする。

use std::path::Path;

use project_bridge::ipc::Response;

use super::current::CurrentProject;
use crate::cases::{RepoRef, ReportBasis};
use crate::local::{self, Location};
use crate::{backlog, github, knowledge};

/// 共有フォルダに変数名があるときに添える、読み替え方
const SHARE_NAME_NOTE: &str = "\n  「名前 = 場所」の名前は、利用者が付けた変数名。文書などに ${名前} とあれば、この場所に読み替える。環境変数には入っていないので、コマンドには実際の場所を書く。";

/// つないだリポジトリの名前
pub(super) fn names(repos: &[&RepoRef]) -> String {
    if repos.is_empty() {
        return "指定なし".into();
    }
    let names: Vec<&str> = repos.iter().map(|r| r.full_name.as_str()).collect();
    names.join("、")
}

impl CurrentProject {
    /// リポジトリの作業報告のもとにするもの
    fn report_basis(&self, repo: &RepoRef) -> String {
        if self.case.report_basis(repo.id) == Some(&ReportBasis::GithubIssues) {
            return format!("GitHub の Issue（{}）", repo.full_name);
        }
        self.case.report_project(repo.id).map_or_else(
            || "未設定".to_string(),
            |p| format!("Backlog の {} {}（{}）", p.key, p.name, p.space),
        )
    }

    pub(super) fn describe(&self) -> String {
        let mut text = format!(
            "案件: {}\nフォルダ: {}\nGitHub: {}\n  作業報告のもとにするもの: {}\n  運用: {}",
            self.case.name,
            self.location.label(),
            self.repo.full_name,
            self.report_basis(&self.repo),
            self.case.workflow(self.repo.id).describe()
        );
        let issue_repos = self.case.issue_repos();
        if self.case.projects.is_empty() && issue_repos.is_empty() {
            text.push_str("\nタスク管理: 未設定");
        }
        for repo in issue_repos {
            text.push_str(&format!(
                "\nタスク管理: GitHub の Issue（{}）",
                repo.full_name
            ));
        }
        for p in &self.case.projects {
            text.push_str(&format!(
                "\nタスク管理: Backlog の {} {}（{}、対応するリポジトリ: {}）\n  {}",
                p.key,
                p.name,
                p.space,
                names(&self.case.repos_of_project(p)),
                p.usage.describe()
            ));
        }
        for (repo, locations) in &self.others {
            let places: Vec<String> = locations.iter().map(Location::label).collect();
            let places = if places.is_empty() {
                "この PC のフォルダは未設定".to_string()
            } else {
                places.join("、")
            };
            text.push_str(&format!(
                "\n同じ案件のリポジトリ: {}（{places}）\n  作業報告のもとにするもの: {}\n  運用: {}",
                repo.full_name,
                self.report_basis(repo),
                self.case.workflow(repo.id).describe()
            ));
        }
        for share in &self.case.shares {
            let state = if Path::new(share).is_dir() {
                "この PC にあり"
            } else {
                "この PC に見つからない"
            };
            let name = self.case.share_name(share);
            let name = name.map_or_else(String::new, |name| format!("{name} = "));
            text.push_str(&format!(
                "\n共有フォルダ（原本の置き場所）: {name}{share}（{state}、取り込むリポジトリ: {}）",
                names(&self.case.repos_of_share(share))
            ));
        }
        if !self.case.share_names.is_empty() {
            text.push_str(SHARE_NAME_NOTE);
        }
        text
    }

    /// 状態を判断するための事実を集める。評価はしない。
    /// 一部が取れなくても、ほかは返す
    pub(super) fn status(&self) -> String {
        let (code, rules, knowledge, others, issues, backlog) = std::thread::scope(|scope| {
            let code = scope.spawn(|| self.code_status());
            let rules = scope.spawn(|| self.github_rules());
            let knowledge = scope.spawn(|| knowledge::describe(&self.location));
            let others: Vec<_> = self
                .others
                .iter()
                .filter_map(|(repo, locations)| {
                    let location = locations.first()?;
                    Some((repo, scope.spawn(|| other_knowledge(location))))
                })
                .collect();
            let issues: Vec<_> = self
                .case
                .issue_repos()
                .into_iter()
                .map(|repo| {
                    let read = || github::issues::facts(&repo.full_name).map(|i| i.describe());
                    (repo, scope.spawn(read))
                })
                .collect();
            // Issue だけで管理している案件では、Backlog を探さない
            let backlog = (!self.case.projects.is_empty() || issues.is_empty())
                .then(|| self.for_each_project(backlog::issues::summary));
            let issues: Vec<_> = issues
                .into_iter()
                .map(|(repo, thread)| (repo, thread.join()))
                .collect();
            let others: Vec<_> = others
                .into_iter()
                .map(|(repo, thread)| (repo, thread.join()))
                .collect();
            (
                code.join(),
                rules.join(),
                knowledge.join(),
                others,
                issues,
                backlog,
            )
        });
        let panicked = |_| Err("内部のエラー".to_string());
        let mut sections = vec![
            ("コード".to_string(), code.unwrap_or_else(panicked)),
            (
                "GitHub のブランチと PR のルール".to_string(),
                rules.unwrap_or_else(panicked),
            ),
            ("ナレッジ".to_string(), knowledge.unwrap_or_else(panicked)),
        ];
        for (repo, result) in others {
            sections.push((
                format!("ナレッジ（{}）", repo.full_name),
                result.unwrap_or_else(panicked),
            ));
        }
        for (repo, result) in issues {
            sections.push((
                format!("GitHub の Issue（{}）", repo.full_name),
                result.unwrap_or_else(panicked),
            ));
        }
        sections.extend(backlog.map(|result| ("Backlog".to_string(), result)));

        let mut text = self.describe();
        for (title, result) in sections {
            let body = result.unwrap_or_else(|e| format!("取れなかった: {e}"));
            text.push_str(&format!("\n\n## {title}\n{body}"));
        }
        text
    }

    /// GitHub のルールと、それに合わせた運用
    fn github_rules(&self) -> Response {
        let workflow = self.case.workflow(self.repo.id);
        let rules = github::rules::read(&self.repo.full_name, workflow.target.as_deref())?;
        let plan = workflow.plan(&rules).map_or_else(
            || "まだブランチがないので決まらない".to_string(),
            |plan| plan.describe(),
        );
        Ok(format!("運用: {plan}\n{}", rules.describe()))
    }

    fn code_status(&self) -> Response {
        let status = local::check(&self.location, true).message();
        let last = self
            .location
            .git(&["log", "-1", "--format=%cs"])
            .map_or_else(|_| "なし".to_string(), |date| date.trim().to_string());
        Ok(format!(
            "{status}（リモートとの差は、最後に fetch した時点のもの）\n最後のコミット: {last}"
        ))
    }
}

/// 案件のほかのリポジトリのナレッジ。止まっている WSL は起動しない
fn other_knowledge(location: &Location) -> Response {
    if local::wsl_stopped(location) {
        return Err("WSL が止まっている".into());
    }
    knowledge::describe(location)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::{Audience, Cases, Integration, Link, ProjectLink, Purpose, Usage, Workflow};
    use crate::gateway::current::tests::{folder, project, repo};

    #[test]
    fn describes_everything_in_the_case() {
        let mut cases = Cases::default();
        let id = cases.add("販売システム");
        cases.add_project(id, project("example.backlog.jp", "SHOP"));
        cases.add_share(id, r"C:\ない\共有");
        cases.add_share(id, r"C:\ない\資料");
        cases.set_share_name(id, r"C:\ない\資料", "DOCS_ROOT");
        cases.add_repo(id, repo(1, "example/app"));
        cases.link(
            id,
            Link::Project(ProjectLink::new(&project("example.backlog.jp", "SHOP"), 1)),
        );
        let usage = Usage {
            purposes: vec![Purpose::Customer],
            audience: Some(Audience::Customer),
            ai_write: Some(false),
            note: String::new(),
        };
        cases.set_usage(id, &project("example.backlog.jp", "SHOP"), usage);
        cases.set_report(
            id,
            1,
            Some(ReportBasis::backlog(&project("example.backlog.jp", "SHOP"))),
        );
        cases.add_repo(id, repo(2, "example/docs"));
        cases.set_report(id, 2, Some(ReportBasis::GithubIssues));
        cases.set_workflow(
            id,
            2,
            Workflow {
                integration: Some(Integration::Direct),
                target: Some("develop".into()),
                method: None,
            },
        );
        let text = CurrentProject {
            location: folder(r"C:\app"),
            repo: repo(1, "example/app"),
            case: cases.get(id).unwrap().clone(),
            others: vec![
                (repo(2, "example/docs"), vec![folder(r"C:\docs")]),
                (repo(3, "example/infra"), vec![]),
            ],
        }
        .describe();
        assert_eq!(
            text,
            "案件: 販売システム\nフォルダ: C:\\app\nGitHub: example/app\n\
\x20 作業報告のもとにするもの: Backlog の SHOP SHOP（example.backlog.jp）\n\
\x20 運用: PR を使う（既定） ／ マージ先: 既定のブランチ（既定） ／ マージの方法: 使えるもののうちマージコミットを優先（既定）\n\
タスク管理: GitHub の Issue（example/docs）\n\
タスク管理: Backlog の SHOP SHOP（example.backlog.jp、対応するリポジトリ: example/app）\n\
\x20 用途: お客様連絡 ／ 閲覧範囲: 顧客 ／ AI の書き込み: 不可\n\
同じ案件のリポジトリ: example/docs（C:\\docs）\n\
\x20 作業報告のもとにするもの: GitHub の Issue（example/docs）\n\
\x20 運用: マージ先に直接コミット ／ マージ先: develop\n\
同じ案件のリポジトリ: example/infra（この PC のフォルダは未設定）\n\
\x20 作業報告のもとにするもの: 未設定\n\
\x20 運用: PR を使う（既定） ／ マージ先: 既定のブランチ（既定） ／ マージの方法: 使えるもののうちマージコミットを優先（既定）\n\
共有フォルダ（原本の置き場所）: C:\\ない\\共有（この PC に見つからない、取り込むリポジトリ: 指定なし）
共有フォルダ（原本の置き場所）: DOCS_ROOT = C:\\ない\\資料（この PC に見つからない、取り込むリポジトリ: 指定なし）
  「名前 = 場所」の名前は、利用者が付けた変数名。文書などに ${名前} とあれば、この場所に読み替える。環境変数には入っていないので、コマンドには実際の場所を書く。"
        );
    }
}
