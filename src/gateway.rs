//! Claude Code からのツールの依頼を受けて実行する（MCP ゲートウェイの本体）。
//!
//! 依頼は中継コマンド（`project-bridge-mcp`）から名前付きパイプで届く。
//! 「いまのプロジェクト」は、Claude Code を開いているフォルダ → GitHub のリポジトリ → Backlog のプロジェクト
//! の順に、保存した関連付けをたどって決める。関連付けていないプロジェクトには触れない。

use std::path::{Path, PathBuf};

use project_bridge::ipc::{self, Request, Response};
use serde::Deserialize;

use crate::backlog_issues;
use crate::knowledge;
use crate::links::{self, Links, ProjectRef, RepoRef};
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

/// Claude Code に登録するコマンド。`wsl` が true なら、WSL の中の Claude Code 用
pub fn register_command(wsl: bool) -> Result<String, String> {
    let relay = relay_path()?.to_string_lossy().into_owned();
    let path = if wsl {
        wsl_path(&relay).ok_or("WSL から見える場所にアプリがありません")?
    } else {
        relay
    };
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
            // 1:1 のあいだは 1 つだけ。多対多にしたら、キーに合うものを選ぶ
            current.for_each_project(|project| backlog_issues::detail(project, &key))
        }
        tool => Err(format!("{tool} というツールはありません")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueArguments {
    key: String,
}

fn arguments<T: for<'a> Deserialize<'a>>(value: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("引数が正しくありません（{e}）"))
}

/// Claude Code を開いているフォルダに対応するもの
struct CurrentProject {
    location: Location,
    repo: RepoRef,
    projects: Vec<ProjectRef>,
}

impl CurrentProject {
    fn describe(&self) -> String {
        let mut text = format!(
            "フォルダ: {}\nGitHub: {}",
            self.location.label(),
            self.repo.full_name
        );
        if self.projects.is_empty() {
            text.push_str("\nBacklog: 関連付けなし");
        }
        for p in &self.projects {
            text.push_str(&format!("\nBacklog: {} {}（{}）", p.key, p.name, p.space));
        }
        text
    }

    /// 状態を判断するための事実を集める。評価はしない。
    /// 一部が取れなくても、ほかは返す
    fn status(&self) -> String {
        let (code, knowledge, backlog) = std::thread::scope(|scope| {
            let code = scope.spawn(|| self.code_status());
            let knowledge = scope.spawn(|| knowledge::describe(&self.location));
            let backlog = self.for_each_project(backlog_issues::summary);
            (code.join(), knowledge.join(), backlog)
        });
        let panicked = |_| Err("内部のエラー".to_string());
        let mut text = self.describe();
        for (title, result) in [
            ("コード", code.unwrap_or_else(panicked)),
            ("ナレッジ", knowledge.unwrap_or_else(panicked)),
            ("Backlog", backlog),
        ] {
            let body = result.unwrap_or_else(|e| format!("取れなかった: {e}"));
            text.push_str(&format!("\n\n## {title}\n{body}"));
        }
        text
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

    /// 関連付けたプロジェクトそれぞれで `work` を行い、結果をつなげる
    fn for_each_project(&self, work: impl Fn(&ProjectRef) -> Response) -> Response {
        if self.projects.is_empty() {
            return Err(format!(
                "{} に Backlog のプロジェクトが関連付けられていません。利用者に、project-bridge の画面で関連付けるよう伝えてください",
                self.repo.full_name
            ));
        }
        let results: Result<Vec<String>, String> = self.projects.iter().map(work).collect();
        Ok(results?.join("\n\n"))
    }
}

fn current_project(folder: &Path) -> Result<CurrentProject, String> {
    if folder.as_os_str().is_empty() {
        return Err("Claude Code を開いているフォルダがわかりません".into());
    }
    let (location, remotes) = local_repos::identify(folder)?;
    let links = links::load()?;
    let repo = find_repo(&location, &remotes, &local_repos::load()?, &links)?;
    let projects = links.projects_of(repo.id).cloned().collect();
    Ok(CurrentProject {
        location,
        repo,
        projects,
    })
}

/// フォルダに対応するリポジトリを探す。関連付けたフォルダならそれを使い、
/// なければ（git worktree など）リモートの名前が合うものを、関連付けのあるものから探す
fn find_repo(
    location: &Location,
    remotes: &[String],
    locals: &LocalRepos,
    links: &Links,
) -> Result<RepoRef, String> {
    if let Some(repo) = locals.repo_at(location) {
        return Ok(repo.clone());
    }
    let mut found: Vec<&RepoRef> = Vec::new();
    for repo in locals.repos().chain(links.repos()) {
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
            "{} は project-bridge に関連付けられていません。利用者に、project-bridge の画面でこのフォルダを関連付けるよう伝えてください",
            location.label()
        )),
        repos => {
            let names: Vec<&str> = repos.iter().map(|r| r.full_name.as_str()).collect();
            Err(format!(
                "対応するリポジトリを 1 つに決められません（{}）。利用者に、project-bridge の画面でこのフォルダを関連付けるよう伝えてください",
                names.join("、")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::Cardinality;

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
        let mut links = Links::default();
        links.link(
            repo(2, "example/fork"),
            ProjectRef {
                space: "example.backlog.jp".into(),
                id: 1,
                key: "APP".into(),
                name: "アプリ".into(),
            },
            Cardinality::OneToOne,
        );
        let find = |path: &str, remotes: &[&str]| {
            let remotes: Vec<String> = remotes.iter().map(|r| r.to_string()).collect();
            find_repo(&folder(path), &remotes, &locals, &links).map(|r| r.id)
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
    fn converts_path_for_wsl() {
        assert_eq!(
            wsl_path(r"C:\my app\x.exe").as_deref(),
            Some("/mnt/c/my app/x.exe")
        );
        assert_eq!(wsl_path(r"\\server\share\x.exe"), None);
    }
}
