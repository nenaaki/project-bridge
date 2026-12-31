//! Claude Code からのツールの依頼を受けて実行する（MCP ゲートウェイの本体）。
//!
//! 依頼は中継コマンド（`project-bridge-mcp`）から名前付きパイプで届く。
//! 「いまのプロジェクト」は、Claude Code を開いているフォルダ → GitHub のリポジトリ → 案件
//! の順にたどって決める。案件に入っていないものには触れない。

use std::path::{Path, PathBuf};

use project_bridge::ipc::{self, Request, Response};
use serde::Deserialize;

use crate::backlog_issues;
use crate::cases::{self, Case, Cases, ProjectRef, RepoRef, ReportBasis};
use crate::github_issues;
use crate::github_rules;
use crate::knowledge;
use crate::local_repos::{self, LocalRepos, Location};

/// 待ち受けを始める
pub fn start() -> Result<(), String> {
    let listener = ipc::Listener::bind(&ipc::pipe_name()).map_err(|e| {
        format!("Claude Code からの接続を待ち受けられません。project-bridge がすでに起動していないか確かめてください（{e}）")
    })?;
    std::thread::spawn(move || listener.run(handle));
    Ok(())
}

/// 中継コマンドの場所（アプリと同じフォルダに置く）
fn relay_path() -> Result<PathBuf, String> {
    let app = std::env::current_exe().map_err(|e| e.to_string())?;
    let relay = app.with_file_name("project-bridge-mcp.exe");
    if relay.is_file() {
        Ok(relay)
    } else {
        Err(format!("{} が見つかりません", relay.display()))
    }
}

/// Claude Code に登録する中継コマンドの場所。`wsl` が true なら、WSL の中から見た場所
pub fn relay_for(wsl: bool) -> Result<String, String> {
    let relay = relay_path()?.to_string_lossy().into_owned();
    if wsl {
        wsl_path(&relay).ok_or_else(|| "WSL から見える場所にアプリがありません".into())
    } else {
        Ok(relay)
    }
}

/// Claude Code に登録するコマンド。`wsl` が true なら、WSL の中の Claude Code 用
pub fn register_command(wsl: bool) -> Result<String, String> {
    let path = relay_for(wsl)?;
    Ok(format!(
        "claude mcp add --scope user project-bridge -- '{}'",
        // PowerShell と sh で、' の中の ' の書き方が違う
        path.replace('\'', if wsl { r"'\''" } else { "''" })
    ))
}

/// `C:\app\x.exe` を `/mnt/c/app/x.exe` にする
fn wsl_path(path: &str) -> Option<String> {
    let (drive, rest) = path.split_once(":\\")?;
    (drive.len() == 1).then(|| {
        format!(
            "/mnt/{}/{}",
            drive.to_ascii_lowercase(),
            rest.replace('\\', "/")
        )
    })
}

fn handle(request: Request) -> Response {
    let current = current_project(Path::new(&request.folder))?;
    match request.tool.as_str() {
        "current_project" => Ok(current.describe()),
        "project_status" => Ok(current.status()),
        "backlog_issues" => {
            let options = arguments(request.arguments)?;
            current.for_each_project(|project| backlog_issues::list(project, &options))
        }
        "backlog_issue" => {
            let IssueArguments { key } = arguments(request.arguments)?;
            current.issue(&key)
        }
        "github_issues" => {
            let options = arguments(request.arguments)?;
            current.for_each_issue_repo(|repo| github_issues::list(&repo.full_name, &options))
        }
        "github_issue" => {
            let GithubIssueArguments { number, repo } = arguments(request.arguments)?;
            let repo = current.issue_repo(repo.as_deref())?;
            github_issues::detail(&repo.full_name, number)
        }
        tool => Err(format!("{tool} というツールはありません")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueArguments {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GithubIssueArguments {
    number: u64,
    /// `owner/name`。タスク管理に使うリポジトリが 1 つなら省ける
    repo: Option<String>,
}

fn arguments<T: for<'a> Deserialize<'a>>(value: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("引数が正しくありません（{e}）"))
}

/// Claude Code を開いているフォルダに対応するもの
struct CurrentProject {
    location: Location,
    repo: RepoRef,
    case: Case,
    /// 案件のほかのリポジトリと、この PC での場所
    others: Vec<(RepoRef, Vec<Location>)>,
}

/// つないだリポジトリの名前
fn names(repos: &[&RepoRef]) -> String {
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

    fn describe(&self) -> String {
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
            text.push_str(&format!(
                "\n共有フォルダ（原本の置き場所）: {share}（{state}、取り込むリポジトリ: {}）",
                names(&self.case.repos_of_share(share))
            ));
        }
        text
    }

    /// 状態を判断するための事実を集める。評価はしない。
    /// 一部が取れなくても、ほかは返す
    fn status(&self) -> String {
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
                    let read = || github_issues::facts(&repo.full_name).map(|i| i.describe());
                    (repo, scope.spawn(read))
                })
                .collect();
            // Issue だけで管理している案件では、Backlog を探さない
            let backlog = (!self.case.projects.is_empty() || issues.is_empty())
                .then(|| self.for_each_project(backlog_issues::summary));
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
        let rules = github_rules::read(&self.repo.full_name, workflow.target.as_deref())?;
        let plan = workflow.plan(&rules).map_or_else(
            || "まだブランチがないので決まらない".to_string(),
            |plan| plan.describe(),
        );
        Ok(format!("運用: {plan}\n{}", rules.describe()))
    }

    fn code_status(&self) -> Response {
        let status = local_repos::check(&self.location, true).message();
        let last = self
            .location
            .git(&["log", "-1", "--format=%cs"])
            .map_or_else(|_| "なし".to_string(), |date| date.trim().to_string());
        Ok(format!(
            "{status}（リモートとの差は、最後に fetch した時点のもの）\n最後のコミット: {last}"
        ))
    }

    /// 課題 1 件。キーの前半が合うプロジェクトを先に見る
    /// （プロジェクトキーは変えられるので、合うものがなければ全部を見る）
    fn issue(&self, key: &str) -> Response {
        let matching = projects_for_key(&self.case.projects, key);
        first_success(self.require_projects()?, &matching, |project| {
            backlog_issues::detail(project, key)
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

    fn for_each_issue_repo(&self, work: impl Fn(&RepoRef) -> Response) -> Response {
        let repos = self.require_issue_repos()?;
        join_results(
            repos
                .into_iter()
                .map(|repo| (repo.full_name.as_str(), work(repo)))
                .collect(),
        )
    }

    /// Issue を読むリポジトリを 1 つに決める。番号はリポジトリごとなので、複数あれば指定が要る
    fn issue_repo(&self, name: Option<&str>) -> Result<&RepoRef, String> {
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
    fn for_each_project(&self, work: impl Fn(&ProjectRef) -> Response) -> Response {
        join_results(
            self.require_projects()?
                .iter()
                .map(|project| (project.key.as_str(), work(project)))
                .collect(),
        )
    }
}

/// 案件のほかのリポジトリのナレッジ。止まっている WSL は起動しない
fn other_knowledge(location: &Location) -> Response {
    if local_repos::wsl_stopped(location) {
        return Err("WSL が止まっている".into());
    }
    knowledge::describe(location)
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

fn current_project(folder: &Path) -> Result<CurrentProject, String> {
    if folder.as_os_str().is_empty() {
        return Err("Claude Code を開いているフォルダがわかりません".into());
    }
    let (location, remotes) = local_repos::identify(folder)?;
    let cases = cases::load()?;
    let locals = local_repos::load()?;
    let (repo, case) = in_case(find_repo(&location, &remotes, &locals, &cases)?, &cases)?;
    let others = case
        .repos
        .iter()
        .filter(|r| r.id != repo.id)
        .map(|r| (r.clone(), locals.locations_of(r.id).cloned().collect()))
        .collect();
    Ok(CurrentProject {
        location,
        repo,
        case,
        others,
    })
}

/// リポジトリの入っている案件。リポジトリの表示用の名前は、画面と同じ案件のほうの控えにする
/// （作業場所のほうの控えは、名前が変わったあとも古いままのことがある）
fn in_case(repo: RepoRef, cases: &Cases) -> Result<(RepoRef, Case), String> {
    cases
        .case_of(repo.id)
        .and_then(|case| {
            let repo = case.repos.iter().find(|r| r.id == repo.id)?;
            Some((repo.clone(), case.clone()))
        })
        .ok_or_else(|| {
            format!(
                "{} はどの案件にも入っていません。利用者に、project-bridge の画面で案件に追加するよう伝えてください",
                repo.full_name
            )
        })
}

/// フォルダに対応するリポジトリを探す。関連付けたフォルダならそれを使い、
/// なければ（git worktree など）リモートの名前が合うものを、登録したものから探す
fn find_repo(
    location: &Location,
    remotes: &[String],
    locals: &LocalRepos,
    cases: &Cases,
) -> Result<RepoRef, String> {
    if let Some(repo) = locals.repo_at(location) {
        return Ok(repo.clone());
    }
    let mut found: Vec<&RepoRef> = Vec::new();
    for repo in locals.repos().chain(cases.repos()) {
        let matches = remotes
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&repo.full_name));
        if matches && !found.iter().any(|r| r.id == repo.id) {
            found.push(repo);
        }
    }
    match found.as_slice() {
        [repo] => Ok((*repo).clone()),
        [] => Err(format!(
            "{} は project-bridge の案件に入っていません。利用者に、project-bridge の画面でこのフォルダを案件に追加するよう伝えてください",
            location.label()
        )),
        repos => {
            let names: Vec<&str> = repos.iter().map(|r| r.full_name.as_str()).collect();
            Err(format!(
                "対応するリポジトリを 1 つに決められません（{}）。利用者に、project-bridge の画面でこのフォルダを案件に追加するよう伝えてください",
                names.join("、")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cases::{Link, ProjectLink};
    use crate::project_usage::{Audience, Purpose, Usage};
    use crate::workflow::{Integration, Workflow};

    fn repo(id: u64, full_name: &str) -> RepoRef {
        RepoRef {
            id,
            full_name: full_name.into(),
        }
    }

    fn folder(path: &str) -> Location {
        Location::Windows { path: path.into() }
    }

    #[test]
    fn finds_repo_by_folder_then_by_remote() {
        let mut locals = LocalRepos::default();
        locals.link(repo(1, "example/app"), folder(r"C:\app"));
        let mut cases = Cases::default();
        let id = cases.add("A");
        cases.add_repo(id, repo(2, "example/fork"));
        let find = |path: &str, remotes: &[&str]| {
            let remotes: Vec<String> = remotes.iter().map(|r| r.to_string()).collect();
            find_repo(&folder(path), &remotes, &locals, &cases).map(|r| r.id)
        };
        // 関連付けたフォルダは、リモートがいくつあっても迷わない（大文字小文字は区別しない）
        assert_eq!(find(r"c:\APP", &["example/app", "example/fork"]), Ok(1));
        // worktree などは、リモートの名前で探す
        assert_eq!(find(r"C:\worktree", &["Example/App"]), Ok(1));
        assert_eq!(find(r"C:\worktree", &["example/fork"]), Ok(2));
        assert!(find(r"C:\worktree", &["example/app", "example/fork"]).is_err());
        assert!(find(r"C:\other", &["example/other"]).is_err());
    }

    #[test]
    fn uses_repo_name_in_the_case() {
        let mut cases = Cases::default();
        let id = cases.add("A");
        cases.add_repo(id, repo(1, "example/new-name"));
        let (found, case) = in_case(repo(1, "example/old-name"), &cases).unwrap();
        assert_eq!(
            (found.full_name.as_str(), case.id),
            ("example/new-name", id)
        );
        assert!(in_case(repo(2, "example/other"), &cases).is_err());
    }

    fn project(space: &str, key: &str) -> ProjectRef {
        ProjectRef {
            space: space.into(),
            id: 1,
            key: key.into(),
            name: key.into(),
            usage: Default::default(),
        }
    }

    #[test]
    fn describes_everything_in_the_case() {
        let mut cases = Cases::default();
        let id = cases.add("販売システム");
        cases.add_project(id, project("example.backlog.jp", "SHOP"));
        cases.add_share(id, r"C:\ない\共有");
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
共有フォルダ（原本の置き場所）: C:\\ない\\共有（この PC に見つからない、取り込むリポジトリ: 指定なし）"
        );
    }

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

    #[test]
    fn converts_path_for_wsl() {
        assert_eq!(
            wsl_path(r"C:\my app\x.exe").as_deref(),
            Some("/mnt/c/my app/x.exe")
        );
        assert_eq!(wsl_path(r"\\server\share\x.exe"), None);
    }
}
