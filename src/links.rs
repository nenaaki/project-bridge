//! GitHub のリポジトリと Backlog のプロジェクトの関連付け。
//!
//! 関連付けは「リポジトリ ↔ プロジェクト」の組の並びとして持つので、形としては多対多を表せる。
//! 当面は 1:1 にするため、組を足すときに [`CARDINALITY`] に従って古い組を外す。
//! 多対多にするときは [`CARDINALITY`] を [`Cardinality::ManyToMany`] に変える。
//!
//! 保存先は `%APPDATA%\project-bridge\links.json`。秘密情報ではないが、組織名などが入るので
//! リポジトリの中には置かない。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 保存ファイルの形の版（形を変えたら上げて、読むときに移し替える）
const FILE_VERSION: u32 = 1;

/// 関連付けの数の決まり
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cardinality {
    /// 1 つのリポジトリには 1 つのプロジェクト、1 つのプロジェクトには 1 つのリポジトリ
    OneToOne,
    /// いくつでも（多対多にするときに使う。いまはテストからだけ使う）
    #[cfg_attr(not(test), allow(dead_code))]
    ManyToMany,
}

/// いまの決まり
pub const CARDINALITY: Cardinality = Cardinality::OneToOne;

/// 関連付けるリポジトリ。名前は変えられることがあるので、見分けるのは GitHub の ID で行う
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRef {
    pub id: u64,
    /// 表示用の `owner/name`（関連付けたときのもの）
    pub full_name: String,
}

/// 関連付ける Backlog のプロジェクト。プロジェクトキーは変えられることがあるので、
/// 見分けるのはスペースとプロジェクト ID で行う
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRef {
    /// スペースのホスト名（例: example.backlog.jp）
    pub space: String,
    pub id: u64,
    /// 表示用のプロジェクトキー（例: PROJ）
    pub key: String,
    /// 表示用のプロジェクト名
    pub name: String,
}

impl ProjectRef {
    fn same(&self, other: &ProjectRef) -> bool {
        self.space == other.space && self.id == other.id
    }
}

/// 関連付け 1 組
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub repo: RepoRef,
    pub project: ProjectRef,
}

/// 関連付けの全体
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Links {
    links: Vec<Link>,
}

/// 保存ファイルの中身
#[derive(Debug, Serialize, Deserialize)]
struct LinksFile {
    version: u32,
    links: Vec<Link>,
}

impl Links {
    /// リポジトリに関連付けたプロジェクト
    pub fn projects_of(&self, repo_id: u64) -> impl Iterator<Item = &ProjectRef> {
        self.links
            .iter()
            .filter(move |l| l.repo.id == repo_id)
            .map(|l| &l.project)
    }

    /// プロジェクトに関連付けたリポジトリ
    pub fn repos_of<'a>(&'a self, project: &'a ProjectRef) -> impl Iterator<Item = &'a RepoRef> {
        self.links
            .iter()
            .filter(move |l| l.project.same(project))
            .map(|l| &l.repo)
    }

    /// 関連付ける。`cardinality` が 1:1 なら、そのリポジトリとそのプロジェクトの古い組を外す
    pub fn link(&mut self, repo: RepoRef, project: ProjectRef, cardinality: Cardinality) {
        match cardinality {
            Cardinality::OneToOne => self
                .links
                .retain(|l| l.repo.id != repo.id && !l.project.same(&project)),
            Cardinality::ManyToMany => self
                .links
                .retain(|l| !(l.repo.id == repo.id && l.project.same(&project))),
        }
        self.links.push(Link { repo, project });
    }

    /// 関連付けを外す
    pub fn unlink(&mut self, repo_id: u64, project: &ProjectRef) {
        self.links
            .retain(|l| !(l.repo.id == repo_id && l.project.same(project)));
    }

    /// 保存ファイルを読む（なければ空）
    pub fn load_from(path: &Path) -> Result<Self, String> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("関連付けを読めません（{e}）")),
        };
        let file: LinksFile = serde_json::from_str(&text)
            .map_err(|e| format!("関連付けのファイルが壊れています（{e}）"))?;
        if file.version > FILE_VERSION {
            return Err(format!(
                "関連付けのファイルが新しい版（{}）で書かれています。アプリを更新してください",
                file.version
            ));
        }
        Ok(Self { links: file.links })
    }

    /// 保存ファイルに書く。書きかけで壊れないよう、別のファイルに書いてから置き換える
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let file = LinksFile {
            version: FILE_VERSION,
            links: self.links.clone(),
        };
        let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("保存先を作れません（{e}）"))?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| format!("関連付けを保存できません（{e}）"))?;
        fs::rename(&tmp, path).map_err(|e| format!("関連付けを保存できません（{e}）"))
    }
}

/// 既定の保存先（`%APPDATA%\project-bridge\links.json`）
pub fn default_path() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA").ok_or("APPDATA が設定されていません")?;
    Ok(PathBuf::from(appdata)
        .join("project-bridge")
        .join("links.json"))
}

/// 既定の保存先から読む
pub fn load() -> Result<Links, String> {
    Links::load_from(&default_path()?)
}

/// 既定の保存先に書く
pub fn save(links: &Links) -> Result<(), String> {
    links.save_to(&default_path()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(id: u64) -> RepoRef {
        RepoRef {
            id,
            full_name: format!("owner/repo{id}"),
        }
    }

    fn project(space: &str, id: u64) -> ProjectRef {
        ProjectRef {
            space: space.into(),
            id,
            key: format!("P{id}"),
            name: format!("プロジェクト{id}"),
        }
    }

    #[test]
    fn one_to_one_replaces_both_sides() {
        let mut links = Links::default();
        links.link(repo(1), project("a.backlog.jp", 10), Cardinality::OneToOne);
        // 同じリポジトリを別のプロジェクトへ付け替える
        links.link(repo(1), project("a.backlog.jp", 20), Cardinality::OneToOne);
        assert_eq!(links.projects_of(1).map(|p| p.id).collect::<Vec<_>>(), [20]);
        // 同じプロジェクトを別のリポジトリへ付け替える
        links.link(repo(2), project("a.backlog.jp", 20), Cardinality::OneToOne);
        assert_eq!(links.projects_of(1).count(), 0);
        assert_eq!(
            links
                .repos_of(&project("a.backlog.jp", 20))
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            [2]
        );
    }

    #[test]
    fn many_to_many_keeps_all_pairs_without_duplicates() {
        let mut links = Links::default();
        links.link(
            repo(1),
            project("a.backlog.jp", 10),
            Cardinality::ManyToMany,
        );
        links.link(
            repo(1),
            project("b.backlog.com", 10),
            Cardinality::ManyToMany,
        );
        links.link(
            repo(2),
            project("a.backlog.jp", 10),
            Cardinality::ManyToMany,
        );
        links.link(
            repo(1),
            project("a.backlog.jp", 10),
            Cardinality::ManyToMany,
        );
        // 同じ ID でもスペースが違えば別のプロジェクト
        assert_eq!(links.projects_of(1).count(), 2);
        assert_eq!(links.repos_of(&project("a.backlog.jp", 10)).count(), 2);
    }

    #[test]
    fn unlink_removes_only_that_pair() {
        let mut links = Links::default();
        links.link(
            repo(1),
            project("a.backlog.jp", 10),
            Cardinality::ManyToMany,
        );
        links.link(
            repo(1),
            project("a.backlog.jp", 20),
            Cardinality::ManyToMany,
        );
        links.unlink(1, &project("a.backlog.jp", 10));
        assert_eq!(links.projects_of(1).map(|p| p.id).collect::<Vec<_>>(), [20]);
    }

    #[test]
    fn saves_and_loads_file() {
        let dir = std::env::temp_dir().join(format!("project-bridge-test-{}", std::process::id()));
        let path = dir.join("links.json");
        let mut links = Links::default();
        links.link(repo(1), project("a.backlog.jp", 10), Cardinality::OneToOne);
        links.save_to(&path).unwrap();
        assert_eq!(Links::load_from(&path).unwrap(), links);
        fs::remove_dir_all(&dir).unwrap();
        // ファイルがなければ空
        assert_eq!(Links::load_from(&path).unwrap(), Links::default());
    }

    #[test]
    fn rejects_newer_file_version() {
        let dir =
            std::env::temp_dir().join(format!("project-bridge-test-v-{}", std::process::id()));
        let path = dir.join("links.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, r#"{"version":99,"links":[]}"#).unwrap();
        assert!(Links::load_from(&path).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
