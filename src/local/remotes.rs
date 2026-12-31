//! フォルダが、どのリポジトリのクローンか。

use std::path::Path;

use super::location::Location;
use crate::cases::RepoRef;
use crate::github::api;

/// フォルダがあるリポジトリの一番上の場所と、そのリモート
fn open(folder: &Path) -> Result<(Location, Vec<RemoteRepo>), String> {
    let selected = Location::from_path(folder);
    let top = selected
        .git(&["rev-parse", "--show-toplevel"])
        .map_err(|e| format!("Git の作業フォルダとして開けません（{e}）"))?;
    let location = selected.with_path(top.trim_end_matches(['\r', '\n']));
    let remotes = remote_repos(&location.git(&["remote", "-v"])?);
    Ok((location, remotes))
}

/// フォルダがあるリポジトリの一番上の場所と、リモートの `owner/name`（UI スレッドでは呼ばない）
pub fn identify(folder: &Path) -> Result<(Location, Vec<String>), String> {
    let (location, remotes) = open(folder)?;
    Ok((location, remotes.into_iter().map(|r| r.name).collect()))
}

/// フォルダがあるリポジトリの一番上の場所と、`repos` のうちそのクローン元のもの（UI スレッドでは呼ばない）
pub fn find_origin<'a>(
    repos: &'a [RepoRef],
    folder: &Path,
) -> Result<(Location, Option<&'a RepoRef>), String> {
    let (location, remotes) = open(folder)?;
    Ok((
        location,
        match_remotes(repos, &remotes, |name| api::repo_id(name).ok()),
    ))
}

/// `repos` のうち、リモートが指すもの。`id_of` は GitHub に問い合わせるので、
/// 名前で見つからないときだけ、リモートごとに 1 回呼ぶ
fn match_remotes<'a>(
    repos: &'a [RepoRef],
    remotes: &[RemoteRepo],
    id_of: impl Fn(&str) -> Option<u64>,
) -> Option<&'a RepoRef> {
    let by_name = repos.iter().find(|repo| {
        remotes
            .iter()
            .any(|r| r.name.eq_ignore_ascii_case(&repo.full_name))
    });
    by_name.or_else(|| {
        // GitHub で名前を変えたあとの古い URL かもしれないので、ID でも比べる
        let ids: Vec<u64> = remotes
            .iter()
            .filter(|r| r.on_github)
            .filter_map(|r| id_of(&r.name))
            .collect();
        repos.iter().find(|repo| ids.contains(&repo.id))
    })
}

/// 選ばれたフォルダが `repo` のクローンかを確かめ、リポジトリの一番上の場所を返す（UI スレッドでは呼ばない）
pub fn inspect(repo: &RepoRef, folder: &Path) -> Result<Location, String> {
    let (location, remotes) = open(folder)?;
    if match_remotes(std::slice::from_ref(repo), &remotes, |name| {
        api::repo_id(name).ok()
    })
    .is_some()
    {
        return Ok(location);
    }
    let found = if remotes.is_empty() {
        "GitHub のリモートがありません".to_string()
    } else {
        let names: Vec<&str> = remotes.iter().map(|r| r.name.as_str()).collect();
        format!("リモートは {}", names.join("、"))
    };
    Err(format!(
        "{} は {} のクローンではないようです（{found}）",
        location.label(),
        repo.full_name
    ))
}

/// リモートが指すリポジトリ
#[derive(Debug, PartialEq, Eq)]
struct RemoteRepo {
    /// `owner/name`
    name: String,
    /// ホストが github.com か（SSH の別名を使っていると false）
    on_github: bool,
}

/// `git remote -v` の出力から、リモートのリポジトリを重複なく取り出す
fn remote_repos(output: &str) -> Vec<RemoteRepo> {
    let mut repos = Vec::new();
    for line in output.lines() {
        let url = line.split_once('\t').map(|(_, rest)| {
            rest.trim_end_matches(" (fetch)")
                .trim_end_matches(" (push)")
        });
        if let Some(repo) = url.and_then(parse_remote_url)
            && !repos.contains(&repo)
        {
            repos.push(repo);
        }
    }
    repos
}

/// `https://github.com/o/r.git`・`ssh://git@github.com/o/r.git`・`git@github.com:o/r.git` を読む
fn parse_remote_url(url: &str) -> Option<RemoteRepo> {
    let (authority, path, scp_like) = match url.split_once("://") {
        Some((_, rest)) => {
            let (authority, path) = rest.split_once('/')?;
            (authority, path, false)
        }
        None => {
            let (authority, path) = url.split_once(':')?;
            (authority, path, true)
        }
    };
    let host = authority.rsplit('@').next()?.split(':').next()?;
    let on_github =
        host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("ssh.github.com");
    // `git@github-work:o/r.git` のように、SSH の設定で別名を付けたホストは名前だけで比べる
    // （点のあるホストは、ほかのサービスとみなす）
    if !on_github && !(scp_like && host.len() > 1 && !host.contains('.')) {
        return None;
    }
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let valid = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (valid(owner) && valid(name)).then(|| RemoteRepo {
        name: path.to_string(),
        on_github,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::{GitState, LocalStatus, TempDir, check, wsl};

    fn repo(id: u64, full_name: &str) -> RepoRef {
        RepoRef {
            id,
            full_name: full_name.into(),
        }
    }

    #[test]
    fn reads_remote_urls() {
        let name = |url: &str| parse_remote_url(url).map(|r| (r.name, r.on_github));
        let github = Some(("example/app".to_string(), true));
        for url in [
            "https://github.com/example/app.git",
            "https://user@github.com/example/app",
            "git@github.com:example/app.git",
            "ssh://git@github.com/example/app.git",
            "ssh://git@ssh.github.com:443/example/app.git",
        ] {
            assert_eq!(name(url), github, "{url}");
        }
        assert_eq!(
            name("git@github-work:example/app.git"),
            Some(("example/app".into(), false))
        );
        for url in [
            "https://example.com/example/app.git",
            "git@example.com:example/app.git",
            "https://github.com.example.com/example/app.git",
            "https://github.com/example/app/extra",
            "C:/work/app",
            "../app",
        ] {
            assert_eq!(name(url), None, "{url}");
        }
    }

    #[test]
    fn matches_remotes_by_name_then_by_id_once() {
        let repos = [repo(1, "example/web"), repo(2, "example/new-app")];
        let asked = std::cell::RefCell::new(Vec::new());
        let find = |urls: &[&str]| {
            let remotes: Vec<RemoteRepo> = urls
                .iter()
                .filter_map(|url| parse_remote_url(url))
                .collect();
            let id_of = |name: &str| {
                asked.borrow_mut().push(name.to_string());
                (name == "example/old-app").then_some(2)
            };
            match_remotes(&repos, &remotes, id_of).map(|r| r.id)
        };
        assert_eq!(find(&["https://github.com/Example/Web.git"]), Some(1));
        // SSH の別名のホストは、GitHub に問い合わせない
        assert_eq!(find(&["git@github-work:example/other.git"]), None);
        assert!(asked.borrow().is_empty());
        // 名前が変わったリポジトリは ID で見つける。問い合わせは、リポジトリの数によらず 1 回
        assert_eq!(find(&["https://github.com/example/old-app.git"]), Some(2));
        assert_eq!(*asked.borrow(), ["example/old-app"]);
    }

    /// 作りたてのリポジトリで、フォルダの確認と状態の読み取りを通して確かめる
    fn check_new_repo(root: &Location) {
        root.git(&["init", "-q", "-b", "main"]).unwrap();
        root.git(&[
            "remote",
            "add",
            "origin",
            "https://github.com/example/app.git",
        ])
        .unwrap();
        let folder = root.windows_path();
        std::fs::create_dir(folder.join("日本語 sub")).unwrap();
        std::fs::write(folder.join("日本語 sub").join("a.txt"), "a").unwrap();

        // 途中のフォルダを選んでも、リポジトリの一番上になる
        let found = inspect(&repo(1, "Example/App"), &folder.join("日本語 sub")).unwrap();
        assert_eq!(
            check(&found, true),
            LocalStatus::Ready(GitState {
                branch: Some("main".into()),
                changes: 1,
                ahead_behind: None,
            })
        );
        assert_eq!(check(&found, true), check(root, true));
    }

    #[test]
    fn inspects_windows_repo() {
        let dir = TempDir::new("local git");
        assert!(inspect(&repo(1, "example/app"), &dir.0).is_err());
        check_new_repo(&Location::from_path(&dir.0));
    }

    /// WSL の既定のディストリビューションを使う（WSL のある PC でだけ `cargo test -- --ignored` で動かす）
    #[test]
    #[ignore = "WSL が要る"]
    fn inspects_wsl_repo() {
        let sh = |script: &str| wsl::run("wsl", &["--exec", "sh", "-c", script]).unwrap();
        let distro = sh("printf %s \"$WSL_DISTRO_NAME\"");
        let path = sh("mktemp -d '/tmp/project bridge.XXXXXX'")
            .trim()
            .to_string();
        assert!(path.starts_with("/tmp/project bridge."));
        let root = Location::Wsl {
            distro,
            path: path.clone(),
        };
        let result = std::panic::catch_unwind(|| check_new_repo(&root));
        wsl::run("wsl", &["--exec", "rm", "-rf", "--", &path]).unwrap();
        result.unwrap();
    }
}
