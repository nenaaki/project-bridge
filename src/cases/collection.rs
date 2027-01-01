//! 案件の全体。足す・外す・つなぐ・移すときの決まりを受け持つ。

use super::case::ShareName;
use super::{Case, Link, ProjectRef, RepoRef, RepoWorkflow, Report, ReportBasis, Usage, Workflow};

/// 案件の全体
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cases {
    pub(super) cases: Vec<Case>,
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
            share_names: Vec::new(),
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

    /// 共有フォルダに変数名を付ける（空なら外す）。付けられない名前なら何もしない
    pub fn set_share_name(&mut self, id: u64, share: &str, name: &str) {
        let Some(case) = self.get_mut(id) else {
            return;
        };
        if !case.shares.iter().any(|s| s == share) || case.check_share_name(share, name).is_err() {
            return;
        }
        case.share_names.retain(|n| n.share != share);
        if !name.is_empty() {
            case.share_names.push(ShareName {
                share: share.into(),
                name: name.into(),
            });
        }
    }

    pub fn remove_share(&mut self, id: u64, path: &str) {
        if let Some(case) = self.get_mut(id) {
            case.shares.retain(|s| s != path);
            case.drop_dangling_links();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::cases::{Audience, ProjectLink, Purpose, ShareLink};
    use crate::github::rules::Method;

    pub fn repo(id: u64) -> RepoRef {
        RepoRef {
            id,
            full_name: format!("owner/repo{id}"),
        }
    }

    pub fn project(space: &str, id: u64) -> ProjectRef {
        ProjectRef {
            space: space.into(),
            id,
            key: format!("P{id}"),
            name: format!("プロジェクト{id}"),
            usage: Usage::default(),
        }
    }

    pub fn project_link(p: u64, repo_id: u64) -> Link {
        Link::Project(ProjectLink::new(&project("a.backlog.jp", p), repo_id))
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
    fn share_names_are_unique_in_the_case_and_go_with_the_share() {
        let mut cases = Cases::default();
        let id = cases.add("A");
        let (a, b) = (r"C:\共有\営業", r"C:\共有\開発");
        cases.add_share(id, a);
        cases.add_share(id, b);
        let name = |cases: &Cases, share| {
            let case = cases.get(id).unwrap();
            case.share_name(share).map(str::to_string)
        };

        cases.set_share_name(id, a, "SALES_DOCS");
        assert_eq!(name(&cases, a).as_deref(), Some("SALES_DOCS"));
        // 自分の名前の書き直しはできる。ほかと重なるもの・使えない文字は断る
        let case = cases.get(id).unwrap();
        assert!(case.check_share_name(a, "sales_docs").is_ok());
        let long = "A".repeat(65);
        for bad in ["sales_docs", "1ST", "A-B", "A B", "営業", "A}", "Ａ", &long] {
            assert!(case.check_share_name(b, bad).is_err(), "{bad}");
        }
        cases.set_share_name(id, b, "sales_docs");
        assert_eq!(name(&cases, b), None);

        cases.set_share_name(id, a, "");
        assert_eq!(name(&cases, a), None);

        // 外した共有フォルダの名前は残さず、ほかで使える
        cases.set_share_name(id, a, "DOCS");
        cases.remove_share(id, a);
        cases.set_share_name(id, b, "DOCS");
        assert_eq!(name(&cases, b).as_deref(), Some("DOCS"));
        cases.set_share_name(id, a, "GONE");
        assert_eq!(cases.get(id).unwrap().share_names.len(), 1);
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
}
