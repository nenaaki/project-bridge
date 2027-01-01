//! 案件の設定の変更案。AI から頼まれ、利用者が画面で項目ごとに承認する。
//!
//! 変更の前後は、覚えておいたものではなく、見るときの案件から求める。頼まれてから承認するまでに
//! 設定が変わっても、画面にはいつも、押したら起きることが出る。
//!
//! AI の書き込みの可否はここに入れない。AI が自分の権限を広げる案を出せないようにするため。

use std::sync::{Arc, Mutex, PoisonError};

use super::{Audience, Case, Cases, Link, ProjectRef, Purpose, ReportBasis, Usage, Workflow};

/// 変更 1 つ。利用者は、この単位で選ぶ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// 線を引く（`on` が false なら外す）
    Link {
        link: Link,
        on: bool,
    },
    Report {
        repo_id: u64,
        basis: Option<ReportBasis>,
    },
    Workflow {
        repo_id: u64,
        workflow: Workflow,
    },
    Usage {
        project: ProjectRef,
        edit: UsageEdit,
    },
}

/// 使い方のうち、頼めるもの
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageEdit {
    Purposes(Vec<Purpose>),
    Audience(Option<Audience>),
    Note(String),
}

/// 変更の前後（画面と文章に出すもの）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub title: String,
    pub before: String,
    pub after: String,
    /// 一緒に変わるものと、気をつけること
    pub also: Vec<String>,
}

impl Preview {
    pub fn is_same(&self) -> bool {
        self.before == self.after
    }
}

impl Change {
    /// いまの案件での、変更の前後。対象が案件から外れていれば None
    pub fn preview(&self, case: &Case) -> Option<Preview> {
        let title = self.title(case)?;
        let mut cases = Cases {
            cases: vec![case.clone()],
        };
        self.apply(&mut cases, case.id);
        let after = cases.get(case.id)?;
        Some(Preview {
            title,
            before: self.value(case),
            after: self.value(after),
            also: self.side_effects(case, after),
        })
    }

    pub fn apply(&self, cases: &mut Cases, id: u64) {
        match self {
            Self::Link { link, on: true } => cases.link(id, link.clone()),
            Self::Link { link, on: false } => cases.unlink(id, link),
            Self::Report { repo_id, basis } => cases.set_report(id, *repo_id, basis.clone()),
            Self::Workflow { repo_id, workflow } => {
                cases.set_workflow(id, *repo_id, workflow.clone())
            }
            Self::Usage { project, edit } => {
                let Some(mut usage) = cases.get(id).and_then(|c| usage_of(c, project)).cloned()
                else {
                    return;
                };
                match edit.clone() {
                    UsageEdit::Purposes(purposes) => usage.purposes = purposes,
                    UsageEdit::Audience(audience) => usage.audience = audience,
                    UsageEdit::Note(note) => usage.note = note,
                }
                cases.set_usage(id, project, usage);
            }
        }
    }

    /// 利用者がよく見てから選ぶよう、はじめは選ばれていない状態で出すか。
    /// 誰まで見られるかの申告と、いまの設定を外すもの
    pub fn needs_care(&self) -> bool {
        match self {
            Self::Link { on, .. } => !on,
            Self::Report { basis, .. } => basis.is_none(),
            Self::Workflow { .. } => false,
            Self::Usage { edit, .. } => match edit {
                UsageEdit::Purposes(purposes) => purposes.is_empty(),
                UsageEdit::Audience(_) => true,
                UsageEdit::Note(note) => note.is_empty(),
            },
        }
    }

    /// 一緒には行えない 2 つか（同じ設定を 2 回変える、外した Backlog を作業報告のもとにする）
    pub fn conflicts(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Link { link: a, .. }, Self::Link { link: b, .. }) => a == b,
            (Self::Report { repo_id: a, .. }, Self::Report { repo_id: b, .. })
            | (Self::Workflow { repo_id: a, .. }, Self::Workflow { repo_id: b, .. }) => a == b,
            (
                Self::Usage {
                    project: a,
                    edit: x,
                },
                Self::Usage {
                    project: b,
                    edit: y,
                },
            ) => a.same(b) && std::mem::discriminant(x) == std::mem::discriminant(y),
            (Self::Link { link, on: false }, Self::Report { repo_id, basis })
            | (Self::Report { repo_id, basis }, Self::Link { link, on: false }) => {
                let needed = basis.as_ref().and_then(|basis| basis.link(*repo_id));
                needed.is_some_and(|needed| *link == Link::Project(needed))
            }
            _ => false,
        }
    }

    /// 外すものを先に行う。外すと作業報告のもとも消えるので、後から決めるものを消さないため
    fn order(&self) -> u8 {
        !matches!(self, Self::Link { on: false, .. }) as u8
    }

    fn title(&self, case: &Case) -> Option<String> {
        let repo = |id: u64| {
            let repo = case.repos.iter().find(|r| r.id == id)?;
            Some(repo.full_name.as_str())
        };
        Some(match self {
            Self::Link { link, .. } => match link {
                Link::Project(link) => {
                    let project = case.projects.iter().find(|p| link.is_of(p))?;
                    format!(
                        "つながり: Backlog の {} ─ {}",
                        project_name(project),
                        repo(link.repo_id)?
                    )
                }
                Link::Share(link) => {
                    let share = case.shares.iter().find(|s| **s == link.share)?;
                    format!("つながり: 共有フォルダ {share} ─ {}", repo(link.repo_id)?)
                }
            },
            Self::Report { repo_id, .. } => format!("作業報告のもと: {}", repo(*repo_id)?),
            Self::Workflow { repo_id, .. } => {
                format!("ブランチと PR の運用: {}", repo(*repo_id)?)
            }
            Self::Usage { project, edit } => {
                let project = case.projects.iter().find(|p| p.same(project))?;
                let label = match edit {
                    UsageEdit::Purposes(_) => "用途",
                    UsageEdit::Audience(_) => "閲覧範囲",
                    UsageEdit::Note(_) => "メモ",
                };
                format!("{label}: Backlog の {}", project_name(project))
            }
        })
    }

    /// この変更の対象の、`case` での値
    fn value(&self, case: &Case) -> String {
        let or_unset = |text: String| {
            if text.is_empty() {
                "未設定".to_string()
            } else {
                text
            }
        };
        match self {
            Self::Link { link, .. } => {
                let linked = match link {
                    Link::Project(link) => case.project_links.contains(link),
                    Link::Share(link) => case.share_links.contains(link),
                };
                if linked { "あり" } else { "なし" }.to_string()
            }
            Self::Report { repo_id, .. } => match case.report_basis(*repo_id) {
                Some(ReportBasis::GithubIssues) => "GitHub の Issue".into(),
                _ => case.report_project(*repo_id).map_or("未設定".into(), |p| {
                    format!("Backlog の {}", project_name(p))
                }),
            },
            Self::Workflow { repo_id, .. } => case.workflow(*repo_id).describe(),
            Self::Usage { project, edit } => {
                let Some(usage) = usage_of(case, project) else {
                    return String::new();
                };
                or_unset(match edit {
                    UsageEdit::Purposes(_) => usage.purpose_labels().join("、"),
                    UsageEdit::Audience(_) => {
                        usage.audience.map_or("", Audience::label).to_string()
                    }
                    UsageEdit::Note(_) => usage.note.clone(),
                })
            }
        }
    }

    fn side_effects(&self, before: &Case, after: &Case) -> Vec<String> {
        let mut effects = Vec::new();
        match self {
            Self::Link { .. } if after.reports.len() < before.reports.len() => {
                effects.push("作業報告のもとにしているので、それも未設定に戻ります".into());
            }
            Self::Report { basis, .. } => {
                if after.project_links.len() > before.project_links.len() {
                    effects.push("つながりの線も引きます".into());
                }
                if after.issues.len() > before.issues.len() {
                    effects.push("この Issue を、タスク管理にも入れます".into());
                }
                if *basis == Some(ReportBasis::GithubIssues) {
                    effects.push("公開リポジトリなら、Issue は誰でも読めます".into());
                }
            }
            _ => {}
        }
        effects
    }
}

fn usage_of<'a>(case: &'a Case, project: &ProjectRef) -> Option<&'a Usage> {
    let project = case.projects.iter().find(|p| p.same(project))?;
    Some(&project.usage)
}

/// 別のスペースの同じキーと間違えないよう、スペースも書く
fn project_name(project: &ProjectRef) -> String {
    format!("{} {}（{}）", project.key, project.name, project.space)
}

/// 変更案のうちの 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub change: Change,
    /// 頼まれたときにわかった、気をつけること（GitHub のルールを確かめられなかったなど）
    pub note: Option<String>,
}

/// 項目ごとの結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Applied,
    /// 利用者が選ばなかった
    NotChosen,
    /// 対象が、案件から外れていた
    Gone,
}

/// 変更案への、利用者の答え
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Waiting,
    Declined,
    /// `Proposal::items` と同じ並び
    Answered(Vec<Answer>),
    /// 設定を保存できなかった
    Failed(String),
}

/// ひとまとめの変更案。複製しても、答えは共有する
#[derive(Debug, Clone)]
pub struct Proposal {
    pub case_id: u64,
    pub items: Arc<Vec<Item>>,
    outcome: Arc<Mutex<Outcome>>,
}

impl Proposal {
    pub fn new(case_id: u64, items: Vec<Item>) -> Self {
        Self {
            case_id,
            items: Arc::new(items),
            outcome: Arc::new(Mutex::new(Outcome::Waiting)),
        }
    }

    /// 同じときに頼まれたものか（中身が同じでも、頼み直したものは別）
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.outcome, &other.outcome)
    }

    pub fn outcome(&self) -> Outcome {
        let outcome = self.outcome.lock();
        outcome.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn answer(&self, outcome: Outcome) {
        *self.outcome.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    }

    /// 選ばれたものだけを `cases` に反映する。`chosen` は `items` と同じ並び
    pub fn apply(&self, cases: &mut Cases, chosen: &[bool]) -> Vec<Answer> {
        let answers: Vec<Answer> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let case = cases.get(self.case_id);
                if !chosen.get(i).is_some_and(|chosen| *chosen) {
                    Answer::NotChosen
                } else if case.is_none_or(|case| item.change.preview(case).is_none()) {
                    Answer::Gone
                } else {
                    Answer::Applied
                }
            })
            .collect();
        let mut changes: Vec<&Change> = self
            .items
            .iter()
            .zip(&answers)
            .filter(|(_, answer)| **answer == Answer::Applied)
            .map(|(item, _)| &item.change)
            .collect();
        changes.sort_by_key(|change| change.order());
        for change in changes {
            change.apply(cases, self.case_id);
        }
        answers
    }
}

#[cfg(test)]
mod tests {
    use super::super::collection::tests::{project, project_link as link, repo};
    use super::*;

    fn cases() -> (Cases, u64) {
        let mut cases = Cases::default();
        let id = cases.add("A");
        cases.add_repo(id, repo(1));
        cases.add_project(id, project("a.backlog.jp", 10));
        cases.add_project(id, project("a.backlog.jp", 20));
        (cases, id)
    }

    fn report(basis: Option<ReportBasis>) -> Change {
        Change::Report { repo_id: 1, basis }
    }

    fn proposal(id: u64, changes: Vec<Change>) -> Proposal {
        let items = changes
            .into_iter()
            .map(|change| Item { change, note: None });
        Proposal::new(id, items.collect())
    }

    #[test]
    fn previews_follow_the_case() {
        let (mut cases, id) = cases();
        let to_backlog = report(Some(ReportBasis::backlog(&project("a.backlog.jp", 10))));
        let preview = to_backlog.preview(cases.get(id).unwrap()).unwrap();
        assert_eq!(preview.title, "作業報告のもと: owner/repo1");
        assert_eq!(preview.before, "未設定");
        assert_eq!(
            preview.after,
            "Backlog の P10 プロジェクト10（a.backlog.jp）"
        );
        assert_eq!(preview.also, ["つながりの線も引きます"]);

        // 頼んだあとで設定が変われば、変更前も変わる
        cases.set_report(id, 1, Some(ReportBasis::GithubIssues));
        let preview = to_backlog.preview(cases.get(id).unwrap()).unwrap();
        assert_eq!(preview.before, "GitHub の Issue");
        to_backlog.apply(&mut cases, id);
        let case = cases.get(id).unwrap();
        assert!(to_backlog.preview(case).unwrap().is_same());

        // 作業報告のもとの線を外すと、どちらも変わることを伝える
        let unlink = Change::Link {
            link: link(10, 1),
            on: false,
        };
        let preview = unlink.preview(case).unwrap();
        assert_eq!(
            (preview.before.as_str(), preview.after.as_str()),
            ("あり", "なし")
        );
        assert_eq!(preview.also.len(), 1);
        // 案件から外れたものは、変えられない
        cases.remove_repo(id, 1);
        assert_eq!(unlink.preview(cases.get(id).unwrap()), None);
    }

    #[test]
    fn applies_only_what_was_chosen() {
        let (mut cases, id) = cases();
        let (a, b) = (project("a.backlog.jp", 10), project("a.backlog.jp", 20));
        cases.set_report(id, 1, Some(ReportBasis::backlog(&a)));
        let before = Usage {
            ai_write: Some(false),
            ..Usage::default()
        };
        cases.set_usage(id, &a, before);
        let usage = |edit| Change::Usage {
            project: a.clone(),
            edit,
        };
        let asked = proposal(
            id,
            vec![
                report(Some(ReportBasis::backlog(&b))),
                // 後に並んでいても先に外すので、上で決めた作業報告のもとは消えない
                Change::Link {
                    link: link(10, 1),
                    on: false,
                },
                usage(UsageEdit::Note("メモ".into())),
                usage(UsageEdit::Audience(Some(Audience::Own))),
                Change::Workflow {
                    repo_id: 9,
                    workflow: Workflow::default(),
                },
            ],
        );
        let answers = asked.apply(&mut cases, &[true, true, true, false, true]);
        use Answer::{Applied, Gone, NotChosen};
        assert_eq!(answers, [Applied, Applied, Applied, NotChosen, Gone]);
        let case = cases.get(id).unwrap();
        assert_eq!(case.report_project(1).map(|p| p.id), Some(20));
        assert_eq!(case.project_links.len(), 1);
        // 頼めない AI の書き込みの可否は、そのまま残る
        let usage = &case.projects[0].usage;
        assert_eq!((usage.note.as_str(), usage.audience), ("メモ", None));
        assert_eq!(usage.ai_write, Some(false));
    }

    #[test]
    fn finds_conflicts_and_changes_that_need_care() {
        let a = project("a.backlog.jp", 10);
        let unlink = Change::Link {
            link: link(10, 1),
            on: false,
        };
        let basis = report(Some(ReportBasis::backlog(&a)));
        assert!(unlink.conflicts(&basis) && basis.conflicts(&unlink));
        assert!(basis.conflicts(&report(None)));
        assert!(!unlink.conflicts(&report(Some(ReportBasis::GithubIssues))));
        let usage = |edit| Change::Usage {
            project: a.clone(),
            edit,
        };
        let audience = usage(UsageEdit::Audience(Some(Audience::Partner)));
        let note = usage(UsageEdit::Note("メモ".into()));
        assert!(!audience.conflicts(&note));
        assert!(audience.needs_care() && unlink.needs_care() && report(None).needs_care());
        assert!(!note.needs_care() && !basis.needs_care());
    }
}
