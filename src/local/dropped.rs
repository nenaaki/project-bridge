//! 画面に落とされたフォルダを、作業場所と共有フォルダのどちらとして扱うかを決める。

use std::path::Path;

use super::location::Location;
use super::remotes;
use crate::cases::RepoRef;

/// 落とされたフォルダを何として扱うか
#[derive(Debug, PartialEq, Eq)]
pub enum Folder {
    /// リポジトリの作業場所
    Local(RepoRef, Location),
    /// 共有フォルダ
    Share(String),
}

/// 落とされたフォルダを調べる（UI スレッドでは呼ばない）。
/// Git の作業フォルダなら案件のリポジトリの作業場所、そうでなければ共有フォルダとして扱う。
/// `target` は、フォルダを落とした先のリポジトリ
pub fn examine(
    folder: &Path,
    repos: &[RepoRef],
    target: Option<&RepoRef>,
) -> Result<Folder, String> {
    if !folder.is_dir() {
        return Err(format!("{} はフォルダではありません", folder.display()));
    }
    if !folder.ancestors().any(|f| f.join(".git").exists()) {
        return Ok(Folder::Share(folder.to_string_lossy().into_owned()));
    }
    if let Some(repo) = target {
        let location = remotes::inspect(repo, folder)?;
        return Ok(Folder::Local(repo.clone(), location));
    }
    let (location, repo) = remotes::find_origin(repos, folder)?;
    repo.map(|repo| Folder::Local(repo.clone(), location.clone()))
        .ok_or_else(|| {
            format!(
                "{} は、この案件のどのリポジトリのクローンでもありません。先にリポジトリを案件に入れてください",
                location.label()
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(id: u64, name: &str) -> RepoRef {
        RepoRef {
            id,
            full_name: name.into(),
        }
    }

    #[test]
    fn tells_clones_from_shared_folders() {
        let dir = std::env::temp_dir().join(format!("project-bridge-drop-{}", std::process::id()));
        let (clone, share) = (dir.join("clone"), dir.join("share"));
        std::fs::create_dir_all(&clone).unwrap();
        std::fs::create_dir_all(&share).unwrap();
        let location = Location::from_path(&clone);
        location.git(&["init", "-q"]).unwrap();
        location
            .git(&[
                "remote",
                "add",
                "origin",
                "git@example-work:example/app.git",
            ])
            .unwrap();
        let repos = [repo(1, "example/web"), repo(2, "Example/App")];

        let found = examine(&clone, &repos, None);
        assert!(
            matches!(&found, Ok(Folder::Local(r, _)) if r.id == 2),
            "{found:?}"
        );
        // 落とした先のリポジトリと違うクローンや、案件にないリポジトリのクローンは断る
        assert!(examine(&clone, &repos, Some(&repos[0])).is_err());
        assert!(examine(&clone, &repos[..1], None).is_err());
        assert_eq!(
            examine(&share, &repos, Some(&repos[0])),
            Ok(Folder::Share(share.to_string_lossy().into_owned()))
        );
        assert!(examine(&dir.join("ない"), &repos, None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
