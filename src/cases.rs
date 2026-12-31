//! 案件。Backlog のプロジェクト・GitHub のリポジトリ・共有フォルダを、名前を付けてまとめたもの。
//!
//! どれもいくつでも入れられる。ただし、1 つのリポジトリは 1 つの案件にだけ入れる
//! （Claude Code を開いたフォルダから、案件を 1 つに決めるため）。
//!
//! どの Backlog がどのリポジトリの課題か、どの共有フォルダがどのリポジトリの原本かは、
//! 利用者がつないだ線（`ProjectLink`・`ShareLink`）で持つ。線がなくても、案件に入っていることは変わらない。
//!
//! 保存先は `%APPDATA%\project-bridge\cases.json`。秘密情報ではないが、組織名などが入るので
//! リポジトリの中には置かない。前の版の関連付け（`links.json`）は、最初に 1 回だけ案件に移す。

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::project_usage::Usage;
use crate::store;
use crate::workflow::Workflow;

/// 保存ファイルの形の版（形を変えたら上げて、読むときに移し替える）
const FILE_VERSION: u32 = 6;
const FILE_NAME: &str = "cases.json";
/// エラー文に出す、ファイルの中身の名前
const FILE_LABEL: &str = "案件";
/// 前の版の、リポジトリと Backlog のプロジェクトの関連付け
const OLD_LINKS_FILE_NAME: &str = "links.json";

/// リポジトリ。名前は変えられることがあるので、見分けるのは GitHub の ID で行う
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRef {
    pub id: u64,
    /// 表示用の `owner/name`（登録したときのもの）
    pub full_name: String,
}

impl RepoRef {
    /// `owner/name` の `name`
    pub fn short_name(&self) -> &str {
        self.full_name.rsplit('/').next().unwrap_or(&self.full_name)
    }
}

/// Backlog のプロジェクト。プロジェクトキーは変えられることがあるので、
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
    /// この案件での使い方（版 2 までのファイルにはない）
    #[serde(default)]
    pub usage: Usage,
}

impl ProjectRef {
    pub fn same(&self, other: &ProjectRef) -> bool {
        self.space == other.space && self.id == other.id
    }
}

/// Backlog のプロジェクトとリポジトリをつなぐ線（リポジトリの課題がそこにある）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectLink {
    pub space: String,
    pub project_id: u64,
    pub repo_id: u64,
}

impl ProjectLink {
    pub fn new(project: &ProjectRef, repo_id: u64) -> Self {
        Self {
            space: project.space.clone(),
            project_id: project.id,
            repo_id,
        }
    }

    pub fn is_of(&self, project: &ProjectRef) -> bool {
        self.space == project.space && self.project_id == project.id
    }
}

/// 共有フォルダとリポジトリをつなぐ線（リポジトリのナレッジの原本がそこにある）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareLink {
    pub share: String,
    pub repo_id: u64,
}

/// 図の線 1 本
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Project(ProjectLink),
    Share(ShareLink),
}

/// リポジトリの作業報告を、何の課題をもとに書くか
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportBasis {
    /// 案件の Backlog のプロジェクト。必ず、リポジトリとつないだもの
    Backlog { space: String, project_id: u64 },
    /// そのリポジトリの GitHub の Issue。必ず、案件のタスク管理に入れたもの
    GithubIssues,
}

impl ReportBasis {
    pub fn backlog(project: &ProjectRef) -> Self {
        Self::Backlog {
            space: project.space.clone(),
            project_id: project.id,
        }
    }

    /// Backlog をもとにするときの、リポジトリとの線
    fn link(&self, repo_id: u64) -> Option<ProjectLink> {
        match self {
            Self::Backlog { space, project_id } => Some(ProjectLink {
                space: space.clone(),
                project_id: *project_id,
                repo_id,
            }),
            Self::GithubIssues => None,
        }
    }
}

/// リポジトリごとの、作業報告の設定
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub repo_id: u64,
    pub basis: ReportBasis,
}

/// リポジトリごとの運用の設定
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoWorkflow {
    pub repo_id: u64,
    #[serde(flatten)]
    pub workflow: Workflow,
}

/// 案件 1 つ
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    /// アプリの中で見分けるための番号
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub projects: Vec<ProjectRef>,
    #[serde(default)]
    pub repos: Vec<RepoRef>,
    /// GitHub の Issue をタスク管理に使うリポジトリの ID（版 5 までのファイルにはない）
    #[serde(default)]
    pub issues: Vec<u64>,
    /// この PC での共有フォルダ（原本の置き場所）の場所
    #[serde(default)]
    pub shares: Vec<String>,
    #[serde(default)]
    pub project_links: Vec<ProjectLink>,
    #[serde(default)]
    pub share_links: Vec<ShareLink>,
    /// 作業報告のもとにするもの。リポジトリごとに 1 つまで（版 3 までのファイルにはない）
    #[serde(default)]
    pub reports: Vec<Report>,
    /// ブランチと PR の運用。既定から変えたリポジトリだけ（版 4 までのファイルにはない）
    #[serde(default)]
    pub workflows: Vec<RepoWorkflow>,
}

impl Case {
    /// つないだリポジトリ（線の `repo_id` の並びから）
    fn linked_repos(&self, ids: impl Iterator<Item = u64>) -> Vec<&RepoRef> {
        let ids: Vec<u64> = ids.collect();
        self.repos.iter().filter(|r| ids.contains(&r.id)).collect()
    }

    pub fn repos_of_project(&self, project: &ProjectRef) -> Vec<&RepoRef> {
        let links = self.project_links.iter().filter(|l| l.is_of(project));
        self.linked_repos(links.map(|l| l.repo_id))
    }

    pub fn repos_of_share(&self, share: &str) -> Vec<&RepoRef> {
        let links = self.share_links.iter().filter(|l| l.share == share);
        self.linked_repos(links.map(|l| l.repo_id))
    }

    /// GitHub の Issue をタスク管理に使うリポジトリ
    pub fn issue_repos(&self) -> Vec<&RepoRef> {
        self.issues
            .iter()
            .filter_map(|id| self.repos.iter().find(|r| r.id == *id))
            .collect()
    }

    /// リポジトリの作業報告のもとにするもの（決めていなければ None）
    pub fn report_basis(&self, repo_id: u64) -> Option<&ReportBasis> {
        let report = self.reports.iter().find(|r| r.repo_id == repo_id)?;
        Some(&report.basis)
    }

    /// 作業報告のもとにする Backlog のプロジェクト（Backlog をもとにするときだけ）
    pub fn report_project(&self, repo_id: u64) -> Option<&ProjectRef> {
        let link = self.report_basis(repo_id)?.link(repo_id)?;
        self.projects.iter().find(|p| link.is_of(p))
    }

    /// リポジトリの運用（決めていなければ既定）
    pub fn workflow(&self, repo_id: u64) -> Workflow {
        let found = self.workflows.iter().find(|w| w.repo_id == repo_id);
        found.map(|w| w.workflow.clone()).unwrap_or_default()
    }

    /// 案件に入っていないものへの線と、もとのなくなった作業報告の設定を消す
    fn drop_dangling_links(&mut self) {
        let has_repo = |id: u64| self.repos.iter().any(|r| r.id == id);
        self.project_links
            .retain(|l| has_repo(l.repo_id) && self.projects.iter().any(|p| l.is_of(p)));
        self.share_links
            .retain(|l| has_repo(l.repo_id) && self.shares.contains(&l.share));
        self.workflows.retain(|w| has_repo(w.repo_id));
        self.issues.retain(|id| has_repo(*id));
        self.reports.retain(|report| {
            has_repo(report.repo_id)
                && match report.basis.link(report.repo_id) {
                    Some(link) => self.project_links.contains(&link),
                    None => self.issues.contains(&report.repo_id),
                }
        });
    }

    /// 作業報告のもとにしている Issue を、タスク管理に入れる（タスク管理に Issue がなかった前の版からの移行）
    fn add_reported_issues(&mut self) {
        for report in &self.reports {
            if report.basis == ReportBasis::GithubIssues && !self.issues.contains(&report.repo_id) {
                self.issues.push(report.repo_id);
            }
        }
    }

    /// 入っているものをすべてつなぐ（線を持たなかった前の版からの移行）
    fn link_all(&mut self) {
        for repo in &self.repos {
            let projects = self.projects.iter();
            self.project_links
                .extend(projects.map(|p| ProjectLink::new(p, repo.id)));
            self.share_links
                .extend(self.shares.iter().map(|share| ShareLink {
                    share: share.clone(),
                    repo_id: repo.id,
                }));
        }
    }
}

/// 案件の全体
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cases {
    cases: Vec<Case>,
}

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
    pub fn iter(&self) -> impl Iterator<Item = &Case> {
        self.cases.iter()
    }

    pub fn get(&self, id: u64) -> Option<&Case> {
        self.cases.iter().find(|c| c.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Case> {
        self.cases.iter_mut().find(|c| c.id == id)
    }

    /// リポジトリが入っている案件
    pub fn case_of(&self, repo_id: u64) -> Option<&Case> {
        self.cases
            .iter()
            .find(|c| c.repos.iter().any(|r| r.id == repo_id))
    }

    /// 案件に入っているリポジトリ
    pub fn repos(&self) -> impl Iterator<Item = &RepoRef> {
        self.cases.iter().flat_map(|c| &c.repos)
    }

    /// 案件を足し、その番号を返す
    pub fn add(&mut self, name: &str) -> u64 {
        let id = self.cases.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        self.cases.push(Case {
            id,
            name: name.to_string(),
            projects: Vec::new(),
            repos: Vec::new(),
            issues: Vec::new(),
            shares: Vec::new(),
            project_links: Vec::new(),
            share_links: Vec::new(),
            reports: Vec::new(),
            workflows: Vec::new(),
        });
        id
    }

    pub fn remove(&mut self, id: u64) {
        self.cases.retain(|c| c.id != id);
    }

    pub fn rename(&mut self, id: u64, name: &str) {
        if let Some(case) = self.get_mut(id) {
            case.name = name.to_string();
        }
    }

    /// リポジトリを入れる（入っていれば、表示用の名前を新しくする）。
    /// ほかの案件に入っていれば、そこから移す（前の案件での線は消え、運用と、Issue をタスク管理に使うことは一緒に移る）
    pub fn add_repo(&mut self, id: u64, repo: RepoRef) {
        if self.get(id).is_none() {
            return;
        }
        let (mut moved, mut uses_issues) = (Vec::new(), false);
        for case in self.cases.iter_mut().filter(|c| c.id != id) {
            moved.extend(case.workflows.extract_if(.., |w| w.repo_id == repo.id));
            uses_issues |= case.issues.contains(&repo.id);
            case.repos.retain(|r| r.id != repo.id);
            case.drop_dangling_links();
        }
        if let Some(case) = self.get_mut(id) {
            case.workflows.extend(moved);
            if uses_issues {
                case.issues.push(repo.id);
            }
            match case.repos.iter_mut().find(|r| r.id == repo.id) {
                Some(old) => *old = repo,
                None => case.repos.push(repo),
            }
        }
    }

    /// 線を引く。両端が案件に入っていなければ何もしない
    pub fn link(&mut self, id: u64, link: Link) {
        let Some(case) = self.get_mut(id) else {
            return;
        };
        match link {
            Link::Project(link) if !case.project_links.contains(&link) => {
                case.project_links.push(link)
            }
            Link::Share(link) if !case.share_links.contains(&link) => case.share_links.push(link),
            _ => {}
        }
        case.drop_dangling_links();
    }

    pub fn unlink(&mut self, id: u64, link: &Link) {
        if let Some(case) = self.get_mut(id) {
            match link {
                Link::Project(link) => case.project_links.retain(|l| l != link),
                Link::Share(link) => case.share_links.retain(|l| l != link),
            }
            case.drop_dangling_links();
        }
    }

    /// リポジトリの作業報告のもとにするものを決める（None なら未設定に戻す）。
    /// つないでいない Backlog ならつなぎ、タスク管理に入れていない Issue なら入れる
    pub fn set_report(&mut self, id: u64, repo_id: u64, basis: Option<ReportBasis>) {
        let Some(case) = self.get_mut(id) else {
            return;
        };
        case.reports.retain(|r| r.repo_id != repo_id);
        if let Some(basis) = basis {
            if let Some(link) = basis.link(repo_id)
                && !case.project_links.contains(&link)
            {
                case.project_links.push(link);
            }
            case.reports.push(Report { repo_id, basis });
            case.add_reported_issues();
        }
        // 両端が案件になければ、ここで線も設定も消える
        case.drop_dangling_links();
    }

    /// リポジトリの運用を決める
    pub fn set_workflow(&mut self, id: u64, repo_id: u64, workflow: Workflow) {
        let Some(case) = self.get_mut(id) else {
            return;
        };
        case.workflows.retain(|w| w.repo_id != repo_id);
        if workflow != Workflow::default() {
            case.workflows.push(RepoWorkflow { repo_id, workflow });
        }
        case.drop_dangling_links();
    }

    pub fn remove_repo(&mut self, id: u64, repo_id: u64) {
        if let Some(case) = self.get_mut(id) {
            case.repos.retain(|r| r.id != repo_id);
            case.drop_dangling_links();
        }
    }

    /// リポジトリの GitHub の Issue を、タスク管理に入れる（リポジトリが案件になければ何もしない）
    pub fn add_issues(&mut self, id: u64, repo_id: u64) {
        if let Some(case) = self.get_mut(id) {
            if !case.issues.contains(&repo_id) {
                case.issues.push(repo_id);
            }
            case.drop_dangling_links();
        }
    }

    pub fn remove_issues(&mut self, id: u64, repo_id: u64) {
        if let Some(case) = self.get_mut(id) {
            case.issues.retain(|i| *i != repo_id);
            case.drop_dangling_links();
        }
    }

    /// Backlog のプロジェクトを入れる（入っていれば、使い方を残して、表示用の名前を新しくする）
    pub fn add_project(&mut self, id: u64, project: ProjectRef) {
        if let Some(case) = self.get_mut(id) {
            match case.projects.iter_mut().find(|p| p.same(&project)) {
                Some(old) => {
                    let usage = std::mem::take(&mut old.usage);
                    *old = ProjectRef { usage, ..project };
                }
                None => case.projects.push(project),
            }
        }
    }

    /// 案件に入っているプロジェクトの使い方を変える
    pub fn set_usage(&mut self, id: u64, project: &ProjectRef, usage: Usage) {
        if let Some(case) = self.get_mut(id)
            && let Some(found) = case.projects.iter_mut().find(|p| p.same(project))
        {
            found.usage = usage;
        }
    }

    pub fn remove_project(&mut self, id: u64, project: &ProjectRef) {
        if let Some(case) = self.get_mut(id) {
            case.projects.retain(|p| !p.same(project));
            case.drop_dangling_links();
        }
    }

    /// 共有フォルダを入れ、登録したときの書き方のパスを返す（Windows のパスは大文字小文字を区別しない）
    pub fn add_share(&mut self, id: u64, path: &str) -> Option<String> {
        let case = self.get_mut(id)?;
        let same = |s: &&String| s.to_lowercase() == path.to_lowercase();
        if let Some(share) = case.shares.iter().find(same) {
            return Some(share.clone());
        }
        case.shares.push(path.to_string());
        Some(path.to_string())
    }

    pub fn remove_share(&mut self, id: u64, path: &str) {
        if let Some(case) = self.get_mut(id) {
            case.shares.retain(|s| s != path);
            case.drop_dangling_links();
        }
    }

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
    use crate::project_usage::{Audience, Purpose};
    use crate::workflow::{Integration, Method};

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
            usage: Usage::default(),
        }
    }

    #[test]
    fn repo_belongs_to_only_one_case() {
        let mut cases = Cases::default();
        let a = cases.add("A");
        let b = cases.add("B");
        cases.add_repo(a, repo(1));
        cases.add_repo(a, repo(2));
        cases.add_repo(b, repo(1));
        assert_eq!(cases.case_of(1).unwrap().id, b);
        assert_eq!(cases.get(a).unwrap().repos, [repo(2)]);
        // ない案件に入れようとしても、いまの案件から消えない
        cases.add_repo(99, repo(1));
        assert_eq!(cases.case_of(1).unwrap().id, b);
        cases.remove_repo(b, 1);
        assert!(cases.case_of(1).is_none());
    }

    #[test]
    fn keeps_many_projects_and_shares_without_duplicates() {
        let mut cases = Cases::default();
        let id = cases.add("A");
        cases.add_project(id, project("a.backlog.jp", 1));
        // 同じ ID でもスペースが違えば別のプロジェクト
        cases.add_project(id, project("b.backlog.com", 1));
        cases.add_project(id, project("a.backlog.jp", 1));
        assert_eq!(cases.get(id).unwrap().projects.len(), 2);
        cases.remove_project(id, &project("a.backlog.jp", 1));
        assert_eq!(
            cases.get(id).unwrap().projects,
            [project("b.backlog.com", 1)]
        );

        cases.add_share(id, r"C:\共有\営業");
        cases.add_share(id, r"c:\共有\営業");
        cases.add_share(id, r"C:\共有\開発");
        assert_eq!(cases.get(id).unwrap().shares.len(), 2);
        cases.remove_share(id, r"C:\共有\営業");
        assert_eq!(cases.get(id).unwrap().shares, [r"C:\共有\開発"]);
    }

    #[test]
    fn keeps_usage_per_case_when_added_again() {
        let mut cases = Cases::default();
        let (a, b) = (cases.add("A"), cases.add("B"));
        let target = project("a.backlog.jp", 1);
        cases.add_project(a, target.clone());
        cases.add_project(b, target.clone());
        let usage = Usage {
            purposes: vec![Purpose::Customer],
            audience: Some(Audience::Customer),
            ai_write: Some(false),
            note: "メモ".into(),
        };
        cases.set_usage(a, &target, usage.clone());
        let renamed = ProjectRef {
            name: "新しい名前".into(),
            ..target
        };
        cases.add_project(a, renamed);
        let found = &cases.get(a).unwrap().projects[0];
        assert_eq!((found.name.as_str(), &found.usage), ("新しい名前", &usage));
        assert_eq!(cases.get(b).unwrap().projects[0].usage, Usage::default());
    }

    fn project_link(p: u64, repo_id: u64) -> Link {
        Link::Project(ProjectLink::new(&project("a.backlog.jp", p), repo_id))
    }

    fn share_link(share: &str, repo_id: u64) -> Link {
        Link::Share(ShareLink {
            share: share.into(),
            repo_id,
        })
    }

    #[test]
    fn links_follow_what_is_in_the_case() {
        let mut cases = Cases::default();
        let (a, b) = (cases.add("A"), cases.add("B"));
        for id in [1, 2] {
            cases.add_repo(a, repo(id));
            cases.add_project(a, project("a.backlog.jp", id * 10));
        }
        cases.add_share(a, r"C:\共有");
        for link in [
            project_link(10, 1),
            project_link(10, 1), // 2 回つないでも 1 本
            project_link(10, 2),
            project_link(20, 2),
            project_link(99, 1), // 案件にないもの
            share_link(r"C:\共有", 1),
            share_link(r"C:\共有", 2),
        ] {
            cases.link(a, link);
        }
        let count = |cases: &Cases, id| {
            let case = cases.get(id).unwrap();
            (case.project_links.len(), case.share_links.len())
        };
        assert_eq!(count(&cases, a), (3, 2));
        let linked = cases.get(a).unwrap();
        assert_eq!(
            linked.repos_of_project(&project("a.backlog.jp", 20)),
            [&repo(2)]
        );
        assert_eq!(linked.repos_of_share(r"C:\共有").len(), 2);

        // 入れ直しても線は残り、線を外しても箱は残る
        cases.add_repo(a, repo(1));
        cases.unlink(a, &project_link(20, 2));
        assert_eq!(count(&cases, a), (2, 2));
        assert_eq!(cases.get(a).unwrap().projects.len(), 2);
        // ほかの案件へ移すと、前の案件での線は消える
        cases.add_repo(b, repo(2));
        assert_eq!((count(&cases, a), count(&cases, b)), ((1, 1), (0, 0)));
        cases.remove_project(a, &project("a.backlog.jp", 10));
        cases.remove_share(a, r"C:\共有");
        assert_eq!(count(&cases, a), (0, 0));
    }

    #[test]
    fn report_project_is_one_per_repo_and_follows_the_link() {
        let mut cases = Cases::default();
        let id = cases.add("A");
        cases.add_repo(id, repo(1));
        cases.add_repo(id, repo(2));
        let (a, b) = (project("a.backlog.jp", 10), project("a.backlog.jp", 20));
        cases.add_project(id, a.clone());
        cases.add_project(id, b.clone());
        let report = |cases: &Cases, repo_id| {
            let case = cases.get(id).unwrap();
            case.report_project(repo_id).map(|p| p.id)
        };
        // つないでいなければつなぎ、選び直すと入れ替わる（前の線は残る）
        cases.set_report(id, 1, Some(ReportBasis::backlog(&a)));
        cases.set_report(id, 1, Some(ReportBasis::backlog(&b)));
        cases.set_report(id, 2, Some(ReportBasis::backlog(&a)));
        assert_eq!((report(&cases, 1), report(&cases, 2)), (Some(20), Some(10)));
        assert_eq!(cases.get(id).unwrap().project_links.len(), 3);
        // 未設定に戻しても線は残り、線を外すと設定も消える
        cases.set_report(id, 2, None);
        cases.unlink(id, &project_link(20, 1));
        assert_eq!((report(&cases, 1), report(&cases, 2)), (None, None));
        assert_eq!(cases.get(id).unwrap().project_links.len(), 2);
        // 案件にないものは決められない
        cases.set_report(
            id,
            1,
            Some(ReportBasis::backlog(&project("a.backlog.jp", 99))),
        );
        assert!(cases.get(id).unwrap().reports.is_empty());
        // GitHub の Issue は、線がなくても決められ、リポジトリを外すと消える
        cases.set_report(id, 1, Some(ReportBasis::GithubIssues));
        let case = cases.get(id).unwrap();
        assert_eq!(case.report_basis(1), Some(&ReportBasis::GithubIssues));
        assert_eq!(
            (case.report_project(1), case.project_links.len()),
            (None, 2)
        );
        cases.remove_repo(id, 1);
        assert!(cases.get(id).unwrap().reports.is_empty());
    }

    #[test]
    fn issues_can_manage_tasks() {
        let mut cases = Cases::default();
        let (a, b) = (cases.add("A"), cases.add("B"));
        cases.add_issues(a, 1);
        assert!(cases.get(a).unwrap().issues.is_empty());
        cases.add_repo(a, repo(1));
        cases.add_repo(a, repo(2));
        cases.add_issues(a, 1);
        cases.add_issues(a, 1);
        // 作業報告のもとに選ぶと、タスク管理にも入る
        cases.set_report(a, 2, Some(ReportBasis::GithubIssues));
        assert_eq!(cases.get(a).unwrap().issue_repos(), [&repo(1), &repo(2)]);
        // タスク管理から外すと、作業報告の設定も消える。リポジトリは残る
        cases.remove_issues(a, 2);
        let case = cases.get(a).unwrap();
        assert_eq!((case.issues.len(), case.reports.len()), (1, 0));
        assert_eq!(case.repos.len(), 2);
        // リポジトリと一緒に移り、一緒に外れる
        cases.add_repo(b, repo(1));
        assert!(cases.get(a).unwrap().issues.is_empty());
        assert_eq!(cases.get(b).unwrap().issues, [1]);
        cases.remove_repo(b, 1);
        assert!(cases.get(b).unwrap().issues.is_empty());
    }

    #[test]
    fn workflow_moves_with_the_repo() {
        let mut cases = Cases::default();
        let (a, b) = (cases.add("A"), cases.add("B"));
        let squash = Workflow {
            method: Some(Method::Squash),
            ..Workflow::default()
        };
        // 案件にないリポジトリのものは持たない
        cases.set_workflow(a, 1, squash.clone());
        assert!(cases.get(a).unwrap().workflows.is_empty());
        cases.add_repo(a, repo(1));
        cases.set_workflow(a, 1, squash.clone());
        cases.add_repo(b, repo(1));
        assert!(cases.get(a).unwrap().workflows.is_empty());
        assert_eq!(cases.get(b).unwrap().workflow(1), squash);
        // 既定に戻したものは保存しない
        cases.set_workflow(b, 1, Workflow::default());
        assert!(cases.get(b).unwrap().workflows.is_empty());
        assert_eq!(cases.get(b).unwrap().workflow(1), Workflow::default());
    }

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
