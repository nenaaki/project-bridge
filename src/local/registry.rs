//! リポジトリと、この PC の作業場所の関連付け。保存先は `local_repos.json`。

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::location::Location;
use crate::cases::RepoRef;
use crate::store;

/// 保存ファイルの形の版（形を変えたら上げて、読むときに移し替える）
const FILE_VERSION: u32 = 1;

const FILE_NAME: &str = "local_repos.json";

/// エラー文に出す、ファイルの中身の名前
const FILE_LABEL: &str = "ローカルリポジトリの関連付け";

/// 関連付け 1 組
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LocalLink {
    repo: RepoRef,
    location: Location,
}

/// 関連付けの全体
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalRepos {
    links: Vec<LocalLink>,
}

/// 保存ファイルの中身
#[derive(Serialize, Deserialize)]
struct LocalReposFile {
    version: u32,
    links: Vec<LocalLink>,
}

impl LocalRepos {
    /// リポジトリに関連付けた場所
    pub fn locations_of(&self, repo_id: u64) -> impl Iterator<Item = &Location> {
        self.links
            .iter()
            .filter(move |l| l.repo.id == repo_id)
            .map(|l| &l.location)
    }

    /// その場所を関連付けたリポジトリ
    pub fn repo_at(&self, location: &Location) -> Option<&RepoRef> {
        self.links
            .iter()
            .find(|l| l.location.same(location))
            .map(|l| &l.repo)
    }

    /// ローカルリポジトリのあるリポジトリ（重複することがある）
    pub fn repos(&self) -> impl Iterator<Item = &RepoRef> {
        self.links.iter().map(|l| &l.repo)
    }

    pub fn locations(&self) -> impl Iterator<Item = &Location> {
        self.links.iter().map(|l| &l.location)
    }

    /// 関連付ける。同じフォルダの古い関連付けは外す
    pub fn link(&mut self, repo: RepoRef, location: Location) {
        self.unlink(&location);
        self.links.push(LocalLink { repo, location });
    }

    /// 関連付けを外す（フォルダには触れない）
    pub fn unlink(&mut self, location: &Location) {
        self.links.retain(|l| !l.location.same(location));
    }

    fn load_from(path: &Path) -> Result<Self, String> {
        let Some(file) = store::read_json::<LocalReposFile>(path, FILE_LABEL)? else {
            return Ok(Self::default());
        };
        store::check_version(file.version, FILE_VERSION, FILE_LABEL)?;
        Ok(Self { links: file.links })
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        let file = LocalReposFile {
            version: FILE_VERSION,
            links: self.links.clone(),
        };
        store::write_json(path, FILE_LABEL, &file)
    }
}

/// 既定の保存先から読む
pub fn load() -> Result<LocalRepos, String> {
    LocalRepos::load_from(&store::path(FILE_NAME)?)
}

/// 既定の保存先に書く
pub fn save(repos: &LocalRepos) -> Result<(), String> {
    repos.save_to(&store::path(FILE_NAME)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::TempDir;

    fn wsl(path: &str) -> Location {
        Location::Wsl {
            distro: "Ubuntu".into(),
            path: path.into(),
        }
    }

    fn windows(path: &str) -> Location {
        Location::Windows { path: path.into() }
    }

    fn repo(id: u64, full_name: &str) -> RepoRef {
        RepoRef {
            id,
            full_name: full_name.into(),
        }
    }

    #[test]
    fn one_repo_can_have_many_folders_but_not_the_reverse() {
        let mut repos = LocalRepos::default();
        repos.link(repo(1, "example/app"), windows(r"C:\app"));
        repos.link(repo(1, "example/app"), wsl("/home/user/app"));
        assert_eq!(repos.locations_of(1).count(), 2);

        repos.link(repo(2, "example/fork"), windows(r"C:\app"));
        assert_eq!(
            repos.locations_of(1).collect::<Vec<_>>(),
            [&wsl("/home/user/app")]
        );
        assert_eq!(repos.locations_of(2).count(), 1);
        repos.unlink(&windows(r"C:\app"));
        assert_eq!(repos.locations().count(), 1);
    }

    #[test]
    fn saves_and_loads_file() {
        let dir = TempDir::new("local-save");
        let path = dir.0.join("sub").join(FILE_NAME);
        assert_eq!(LocalRepos::load_from(&path), Ok(LocalRepos::default()));
        let mut repos = LocalRepos::default();
        repos.link(repo(1, "example/app"), windows(r"C:\app"));
        repos.link(repo(1, "example/app"), wsl("/home/user/app"));
        repos.save_to(&path).unwrap();
        assert_eq!(LocalRepos::load_from(&path), Ok(repos));

        std::fs::write(&path, r#"{"version":99,"links":[]}"#).unwrap();
        assert!(LocalRepos::load_from(&path).is_err());
    }
}
