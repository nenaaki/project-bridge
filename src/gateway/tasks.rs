//! いまの案件のタスク管理（Backlog の課題と GitHub の Issue）から、読む相手を決める。

use project_bridge::ipc::Response;

use super::current::CurrentProject;
use super::report::names;
use crate::backlog;
use crate::cases::{ProjectRef, RepoRef};

impl CurrentProject {
    /// 課題 1 件。キーの前半が合うプロジェクトを先に見る
    /// （プロジェクトキーは変えられるので、合うものがなければ全部を見る）
    pub(super) fn issue(&self, key: &str) -> Response {
        let matching = projects_for_key(&self.case.projects, key);
        first_success(self.require_projects()?, &matching, |project| {
            backlog::issues::detail(project, key)
        })
    }

    /// タスク管理に使う Issue のあるリポジトリ
    fn require_issue_repos(&self) -> Result<Vec<&RepoRef>, String> {
        let repos = self.case.issue_repos();
        if !repos.is_empty() {
            return Ok(repos);
        }
        Err(if self.case.projects.is_empty() {
            format!(
                "案件「{}」のタスク管理が未設定です。利用者に、project-bridge の画面で追加するよう伝えてください",
                self.case.name
            )
        } else {
            format!(
                "案件「{}」のタスク管理に GitHub の Issue は入っていません（Backlog を使っています）。backlog_issues で読んでください",
                self.case.name
            )
        })
    }

    pub(super) fn for_each_issue_repo(&self, work: impl Fn(&RepoRef) -> Response) -> Response {
        let repos = self.require_issue_repos()?;
        join_results(
            repos
                .into_iter()
                .map(|repo| (repo.full_name.as_str(), work(repo)))
                .collect(),
        )
    }

    /// Issue を読むリポジトリを 1 つに決める。番号はリポジトリごとなので、複数あれば指定が要る
    pub(super) fn issue_repo(&self, name: Option<&str>) -> Result<&RepoRef, String> {
        let repos = self.require_issue_repos()?;
        match name {
            None if repos.len() == 1 => Ok(repos[0]),
            None => Err(format!("repo を指定してください（{}）", names(&repos))),
            Some(name) => repos
                .iter()
                .find(|r| r.full_name.eq_ignore_ascii_case(name.trim()))
                .copied()
                .ok_or_else(|| {
                    format!(
                        "{name} の Issue は、この案件のタスク管理に入っていません（入っているもの: {}）",
                        names(&repos)
                    )
                }),
        }
    }

    fn require_projects(&self) -> Result<&[ProjectRef], String> {
        let issue_repos = self.case.issue_repos();
        if self.case.projects.is_empty() && !issue_repos.is_empty() {
            return Err(format!(
                "案件「{}」のタスク管理は GitHub の Issue（{}）で、Backlog は使っていません。github_issues で読んでください",
                self.case.name,
                names(&issue_repos)
            ));
        }
        if self.case.projects.is_empty() {
            return Err(format!(
                "案件「{}」に Backlog のプロジェクトが入っていません。利用者に、project-bridge の画面で追加するよう伝えてください",
                self.case.name
            ));
        }
        Ok(&self.case.projects)
    }

    /// 案件のプロジェクトそれぞれで `work` を行い、結果をつなげる
    pub(super) fn for_each_project(&self, work: impl Fn(&ProjectRef) -> Response) -> Response {
        join_results(
            self.require_projects()?
                .iter()
                .map(|project| (project.key.as_str(), work(project)))
                .collect(),
        )
    }
}

/// 課題キーの前半が、プロジェクトキーと合うもの
fn projects_for_key<'a>(projects: &'a [ProjectRef], key: &str) -> Vec<&'a ProjectRef> {
    let prefix = key.trim().rsplit_once('-').map_or("", |(prefix, _)| prefix);
    projects
        .iter()
        .filter(|p| p.key.eq_ignore_ascii_case(prefix))
        .collect()
}

/// `matching`（なければ `all`）のうち、取れたものをつなげる。1 つも取れなければ、最初の理由を返す
fn first_success(
    all: &[ProjectRef],
    matching: &[&ProjectRef],
    work: impl Fn(&ProjectRef) -> Response,
) -> Response {
    let results: Vec<Response> = if matching.is_empty() {
        all.iter().map(work).collect()
    } else {
        matching.iter().map(|project| work(project)).collect()
    };
    let found: Vec<&str> = results.iter().flatten().map(String::as_str).collect();
    if !found.is_empty() {
        // スペースが違えば同じキーの課題がありうるので、見つかったものは全部渡す
        return Ok(found.join("\n\n"));
    }
    results
        .into_iter()
        .next()
        .unwrap_or_else(|| Err("課題が見つかりません".into()))
}

/// 一部のプロジェクトで失敗しても、ほかの結果は理由を添えて返す。全部失敗したら失敗とする
fn join_results(results: Vec<(&str, Response)>) -> Response {
    let any_ok = results.iter().any(|(_, result)| result.is_ok());
    let texts: Vec<String> = results
        .into_iter()
        .map(|(key, result)| result.unwrap_or_else(|e| format!("{key}: 取れなかった: {e}")))
        .collect();
    let text = texts.join("\n\n");
    if any_ok { Ok(text) } else { Err(text) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::current::tests::project;

    #[test]
    fn looks_up_issue_in_matching_projects() {
        let projects = [
            project("a.backlog.jp", "APP"),
            project("b.backlog.jp", "APP"),
            project("a.backlog.jp", "MY_QA"),
        ];
        let spaces = |key: &str| {
            projects_for_key(&projects, key)
                .iter()
                .map(|p| p.space.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(spaces("app-1"), ["a.backlog.jp", "b.backlog.jp"]);
        assert_eq!(spaces("MY_QA-12"), ["a.backlog.jp"]);
        assert!(spaces("OLD-1").is_empty());

        let only_b = |p: &ProjectRef| {
            if p.space.starts_with('b') {
                Ok("見つかった".to_string())
            } else {
                Err("ない".to_string())
            }
        };
        // キーに合うものがなければ、全部を見る
        assert_eq!(
            first_success(&projects, &[], only_b),
            Ok("見つかった".into())
        );
        assert_eq!(
            first_success(&projects, &[&projects[2]], only_b),
            Err("ない".into())
        );
    }

    #[test]
    fn keeps_results_when_some_projects_fail() {
        assert_eq!(
            join_results(vec![
                ("A", Ok("一覧".into())),
                ("B", Err("期限切れ".into()))
            ]),
            Ok("一覧\n\nB: 取れなかった: 期限切れ".into())
        );
        assert!(join_results(vec![("A", Err("期限切れ".into()))]).is_err());
    }
}
