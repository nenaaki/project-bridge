//! Claude Code を開いているフォルダから、いまの案件を決める。

use std::path::Path;

use crate::cases::{self, Case, Cases, RepoRef};
use crate::local::{self, LocalRepos, Location};

/// Claude Code を開いているフォルダに対応するもの
pub(super) struct CurrentProject {
    pub(super) location: Location,
    pub(super) repo: RepoRef,
    pub(super) case: Case,
    /// 案件のほかのリポジトリと、この PC での場所
    pub(super) others: Vec<(RepoRef, Vec<Location>)>,
}

/// フォルダに対応する案件を決める
pub(super) fn find(folder: &Path) -> Result<CurrentProject, String> {
    if folder.as_os_str().is_empty() {
        return Err("Claude Code を開いているフォルダがわかりません".into());
    }
    let (location, remotes) = local::identify(folder)?;
    let cases = cases::load()?;
    let locals = local::load()?;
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
pub(super) mod tests {
    use super::*;
    use crate::cases::ProjectRef;

    pub fn repo(id: u64, full_name: &str) -> RepoRef {
        RepoRef {
            id,
            full_name: full_name.into(),
        }
    }

    pub fn folder(path: &str) -> Location {
        Location::Windows { path: path.into() }
    }

    pub fn project(space: &str, key: &str) -> ProjectRef {
        ProjectRef {
            space: space.into(),
            id: 1,
            key: key.into(),
            name: key.into(),
            usage: Default::default(),
        }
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
}
