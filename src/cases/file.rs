//! 案件の保存ファイル（`cases.json`）の読み書きと、前の版からの移行。

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Case, Cases, ProjectRef, RepoRef};
use crate::store;

/// 保存ファイルの形の版（形を変えたら上げて、読むときに移し替える）
const FILE_VERSION: u32 = 7;

const FILE_NAME: &str = "cases.json";

/// エラー文に出す、ファイルの中身の名前
const FILE_LABEL: &str = "案件";

/// 前の版の、リポジトリと Backlog のプロジェクトの関連付け
const OLD_LINKS_FILE_NAME: &str = "links.json";

/// 保存ファイルの中身
#[derive(Serialize, Deserialize)]
struct CasesFile {
    version: u32,
    cases: Vec<Case>,
}

/// 前の版の関連付けのファイルの中身
#[derive(Deserialize)]
struct OldLinksFile {
    links: Vec<OldLink>,
}

#[derive(Deserialize)]
struct OldLink {
    repo: RepoRef,
    project: ProjectRef,
}

impl Cases {
    /// リポジトリごとに、その名前の案件を作る（前の版からの移行）
    fn from_old(links: Vec<OldLink>, local_repos: Vec<RepoRef>) -> Self {
        let mut cases = Self::default();
        let linked = links.into_iter().map(|l| (l.repo, Some(l.project)));
        let local = local_repos.into_iter().map(|r| (r, None));
        for (repo, project) in linked.chain(local) {
            let id = match cases.case_of(repo.id) {
                Some(case) => case.id,
                None => {
                    let id = cases.add(repo.short_name());
                    cases.add_repo(id, repo);
                    id
                }
            };
            if let Some(project) = project {
                cases.add_project(id, project);
            }
        }
        cases.cases.iter_mut().for_each(Case::link_all);
        cases
    }

    /// 保存ファイルを読む（なければ None）
    fn load_from(path: &Path) -> Result<Option<Self>, String> {
        let Some(mut file) = store::read_json::<CasesFile>(path, FILE_LABEL)? else {
            return Ok(None);
        };
        store::check_version(file.version, FILE_VERSION, FILE_LABEL)?;
        // 版 1 には線がなく、案件の中はすべてつながっているものとして描いていた
        if file.version < 2 {
            file.cases.iter_mut().for_each(Case::link_all);
        }
        if file.version < 6 {
            file.cases.iter_mut().for_each(Case::add_reported_issues);
        }
        Ok(Some(Self { cases: file.cases }))
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        let file = CasesFile {
            version: FILE_VERSION,
            cases: self.cases.clone(),
        };
        store::write_json(path, FILE_LABEL, &file)
    }
}

/// 前の版の関連付けを読む（なければ空）
fn load_old_links(path: &Path) -> Result<Vec<OldLink>, String> {
    let file = store::read_json::<OldLinksFile>(path, "前の版の関連付け")?;
    Ok(file.map_or_else(Vec::new, |file| file.links))
}

/// 既定の保存先から読む。案件のファイルがまだなければ空
pub fn load() -> Result<Cases, String> {
    Ok(Cases::load_from(&store::path(FILE_NAME)?)?.unwrap_or_default())
}

/// 既定の保存先から読む。案件のファイルがまだなければ、前の版の関連付けから作って保存する
/// （前の版のファイルは消さない）。`local_repos` はローカルのフォルダを関連付けたリポジトリ
pub fn load_or_migrate(local_repos: Vec<RepoRef>) -> Result<Cases, String> {
    let path = store::path(FILE_NAME)?;
    if let Some(cases) = Cases::load_from(&path)? {
        return Ok(cases);
    }
    let cases = Cases::from_old(
        load_old_links(&store::path(OLD_LINKS_FILE_NAME)?)?,
        local_repos,
    );
    cases.save_to(&path)?;
    Ok(cases)
}

/// 既定の保存先に書く
pub fn save(cases: &Cases) -> Result<(), String> {
    cases.save_to(&store::path(FILE_NAME)?)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::cases::collection::tests::{project, project_link, repo};
    use crate::cases::{Audience, Integration, Purpose, ReportBasis, Usage, Workflow};

    #[test]
    fn makes_cases_from_old_links() {
        let link = |r, p| OldLink {
            repo: repo(r),
            project: project("a.backlog.jp", p),
        };
        let cases = Cases::from_old(vec![link(1, 10), link(1, 20)], vec![repo(2), repo(1)]);
        let summary: Vec<_> = cases
            .iter()
            .map(|c| (c.name.as_str(), c.repos.len(), c.project_links.len()))
            .collect();
        assert_eq!(summary, [("repo1", 1, 2), ("repo2", 1, 0)]);
    }

    #[test]
    fn saves_and_loads_file() {
        let dir = std::env::temp_dir().join(format!("project-bridge-cases-{}", std::process::id()));
        let path = dir.join(FILE_NAME);
        assert_eq!(Cases::load_from(&path), Ok(None));
        let mut cases = Cases::default();
        let id = cases.add("販売システム");
        cases.add_repo(id, repo(1));
        cases.add_project(id, project("a.backlog.jp", 10));
        cases.add_share(id, r"C:\共有");
        cases.set_share_name(id, r"C:\共有", "DOCS_ROOT");
        cases.link(id, project_link(10, 1));
        let usage = Usage {
            purposes: vec![Purpose::Task, Purpose::Customer],
            audience: Some(Audience::Partner),
            ai_write: Some(true),
            note: "メモ".into(),
        };
        cases.set_usage(id, &project("a.backlog.jp", 10), usage);
        cases.set_report(
            id,
            1,
            Some(ReportBasis::backlog(&project("a.backlog.jp", 10))),
        );
        cases.set_workflow(
            id,
            1,
            Workflow {
                integration: Some(Integration::Merge),
                target: Some("develop".into()),
                method: None,
            },
        );
        cases.save_to(&path).unwrap();
        assert_eq!(Cases::load_from(&path), Ok(Some(cases)));

        // 線のない版は、すべてつながった状態で読む
        fs::write(
            &path,
            r#"{"version":1,"cases":[{"id":1,"name":"A","projects":[{"space":"a.backlog.jp","id":10,"key":"P","name":"P"}],"repos":[{"id":1,"full_name":"o/a"},{"id":2,"full_name":"o/b"}],"shares":["C:\\s"]}]}"#,
        )
        .unwrap();
        let old = Cases::load_from(&path).unwrap().unwrap();
        let old = old.get(1).unwrap();
        assert_eq!((old.project_links.len(), old.share_links.len()), (2, 2));

        // 使い方のない版は、未設定として読み、線は足さない
        fs::write(
            &path,
            r#"{"version":2,"cases":[{"id":1,"name":"A","projects":[{"space":"a.backlog.jp","id":10,"key":"P","name":"P"}],"repos":[{"id":1,"full_name":"o/a"}]}]}"#,
        )
        .unwrap();
        let old = Cases::load_from(&path).unwrap().unwrap();
        let old = old.get(1).unwrap();
        assert_eq!(old.projects[0].usage, Usage::default());
        assert!(old.project_links.is_empty());

        // Issue をタスク管理に入れられなかった版は、作業報告のもとにしていたものを入れて読む
        fs::write(
            &path,
            r#"{"version":5,"cases":[{"id":1,"name":"A","repos":[{"id":1,"full_name":"o/a"},{"id":2,"full_name":"o/b"}],"reports":[{"repo_id":2,"basis":"github_issues"}]}]}"#,
        )
        .unwrap();
        let old = Cases::load_from(&path).unwrap().unwrap();
        assert_eq!(old.get(1).unwrap().issues, [2]);

        // 変数名のない版は、付いていないものとして読む
        fs::write(
            &path,
            r#"{"version":6,"cases":[{"id":1,"name":"A","shares":["C:\\s"]}]}"#,
        )
        .unwrap();
        let old = Cases::load_from(&path).unwrap().unwrap();
        assert_eq!(old.get(1).unwrap().share_name(r"C:\s"), None);

        fs::write(&path, r#"{"version":99,"cases":[]}"#).unwrap();
        assert!(Cases::load_from(&path).is_err());

        // 前の版のファイル
        let old = dir.join(OLD_LINKS_FILE_NAME);
        assert_eq!(load_old_links(&old).unwrap().len(), 0);
        fs::write(
            &old,
            r#"{"version":1,"links":[{"repo":{"id":1,"full_name":"owner/repo1"},"project":{"space":"a.backlog.jp","id":10,"key":"P","name":"P"}}]}"#,
        )
        .unwrap();
        assert_eq!(load_old_links(&old).unwrap().len(), 1);
        fs::write(&old, "{").unwrap();
        assert!(load_old_links(&old).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
