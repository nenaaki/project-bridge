//! 案件 1 つの中身と、その決まり。

use serde::{Deserialize, Serialize};

use super::usage::Usage;
use super::workflow::Workflow;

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

/// 共有フォルダの変数名。人と PC で違う場所を、文書などで同じ呼び名で指すためのもの
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareName {
    pub share: String,
    pub name: String,
}

/// 変数名の長さの上限
const SHARE_NAME_MAX: usize = 64;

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
    pub(super) fn link(&self, repo_id: u64) -> Option<ProjectLink> {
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
    /// 共有フォルダの変数名。付けたものだけ（版 6 までのファイルにはない）
    #[serde(default)]
    pub share_names: Vec<ShareName>,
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

    /// 共有フォルダの変数名（付けていなければ None）
    pub fn share_name(&self, share: &str) -> Option<&str> {
        let found = self.share_names.iter().find(|n| n.share == share)?;
        Some(&found.name)
    }

    /// 共有フォルダにこの変数名を付けられるか（空は、外すこと）
    pub fn check_share_name(&self, share: &str, name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Ok(());
        }
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if !name.chars().all(allowed) || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(
                "変数名に使えるのは、半角の英字・数字・_ だけです。先頭に数字は使えません".into(),
            );
        }
        if name.len() > SHARE_NAME_MAX {
            return Err(format!("変数名は {SHARE_NAME_MAX} 文字までにしてください"));
        }
        let mut others = self.share_names.iter().filter(|n| n.share != share);
        match others.find(|n| n.name.eq_ignore_ascii_case(name)) {
            Some(other) => Err(format!(
                "{} は、ほかの共有フォルダに付いています",
                other.name
            )),
            None => Ok(()),
        }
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
    pub(super) fn drop_dangling_links(&mut self) {
        let has_repo = |id: u64| self.repos.iter().any(|r| r.id == id);
        self.project_links
            .retain(|l| has_repo(l.repo_id) && self.projects.iter().any(|p| l.is_of(p)));
        self.share_links
            .retain(|l| has_repo(l.repo_id) && self.shares.contains(&l.share));
        self.share_names.retain(|n| self.shares.contains(&n.share));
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
    pub(super) fn add_reported_issues(&mut self) {
        for report in &self.reports {
            if report.basis == ReportBasis::GithubIssues && !self.issues.contains(&report.repo_id) {
                self.issues.push(report.repo_id);
            }
        }
    }

    /// 入っているものをすべてつなぐ（線を持たなかった前の版からの移行）
    pub(super) fn link_all(&mut self) {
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
