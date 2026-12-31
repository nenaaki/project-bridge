//! リポジトリごとの運用（変更をどう入れるか・どのブランチへ・どの方法でマージするか）。
//!
//! 選べるのは、GitHub のルールが許す範囲だけ。ルールのほうは変えない（`github_rules.rs` は読むだけ）。
//! 選ばなかった項目は既定のまま持ち、既定は、そのときのルールに合わせて決める。
//! 選んだあとでルールが変わって合わなくなったら、勝手に直さず、合わないことを伝える。

use serde::{Deserialize, Serialize};

use crate::github_rules::RepoRules;

/// 変更の入れ方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Integration {
    /// 作業ブランチから PR を作る
    #[default]
    PullRequest,
    /// 作業ブランチを、PR を作らずにマージする
    Merge,
    /// ブランチを分けずにコミットする
    Direct,
}

impl Integration {
    const ALL: [Self; 3] = [Self::PullRequest, Self::Merge, Self::Direct];

    pub fn label(self) -> &'static str {
        match self {
            Self::PullRequest => "PR を使う",
            Self::Merge => "PR なしでブランチをマージ",
            Self::Direct => "マージ先に直接コミット",
        }
    }
}

/// マージの方法
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Merge,
    Squash,
    Rebase,
}

impl Method {
    /// 既定にする順（先頭から、使えるもの）
    pub const ALL: [Self; 3] = [Self::Merge, Self::Squash, Self::Rebase];

    pub fn label(self) -> &'static str {
        match self {
            Self::Merge => "マージコミット",
            Self::Squash => "squash",
            Self::Rebase => "rebase",
        }
    }

    /// GitHub の API での名前から
    pub fn from_api(name: &str) -> Option<Self> {
        match name {
            "merge" => Some(Self::Merge),
            "squash" => Some(Self::Squash),
            "rebase" => Some(Self::Rebase),
            _ => None,
        }
    }
}

/// 利用者が選んだ運用。None は既定
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Workflow {
    pub integration: Option<Integration>,
    /// マージ先のブランチ
    pub target: Option<String>,
    pub method: Option<Method>,
}

/// 選ぶもの 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice<T> {
    pub value: T,
    pub label: String,
    pub selected: bool,
    pub is_default: bool,
    /// 選べない理由
    pub blocked: Option<String>,
}

/// ルールと合わせて決まる運用
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub integrations: Vec<Choice<Integration>>,
    pub targets: Vec<Choice<String>>,
    /// 直接コミットするときは空
    pub methods: Vec<Choice<Method>>,
    integration: Integration,
    target: String,
    method: Option<Method>,
    /// 選んだものが、いまのルールに合わないところ
    pub problems: Vec<String>,
}

impl Workflow {
    /// ルールがわからないときの説明（選んだままを書く）
    pub fn describe(&self) -> String {
        let or_default = |text: Option<&str>, default: &str| match text {
            Some(text) => text.to_string(),
            None => format!("{default}（既定）"),
        };
        let integration = or_default(
            self.integration.map(Integration::label),
            Integration::default().label(),
        );
        let target = or_default(self.target.as_deref(), "既定のブランチ");
        let mut text = format!("{integration} ／ マージ先: {target}");
        if self.integration != Some(Integration::Direct) {
            let method = or_default(
                self.method.map(Method::label),
                "使えるもののうちマージコミットを優先",
            );
            text.push_str(&format!(" ／ マージの方法: {method}"));
        }
        text
    }

    /// ルールの許す範囲と、いまの選び方を合わせる。まだブランチがなければ None
    pub fn plan(&self, rules: &RepoRules) -> Option<Plan> {
        let default_target = rules.default_branch()?;
        let target = self.target.as_deref().unwrap_or(default_target);
        let integration = self.integration.unwrap_or_default();
        let mut problems = Vec::new();

        let mut targets: Vec<Choice<String>> = rules
            .targets()
            .map(|name| Choice {
                value: name.to_string(),
                label: name.to_string(),
                selected: name == target,
                is_default: name == default_target,
                blocked: None,
            })
            .collect();
        if !targets.iter().any(|t| t.selected) {
            let reason = format!("マージ先の {target} が GitHub に見つからない");
            targets.push(Choice {
                value: target.to_string(),
                label: target.to_string(),
                selected: true,
                is_default: false,
                blocked: Some(reason.clone()),
            });
            problems.push(reason);
        }

        let no_pull_request = rules.pull_request_needed(target);
        let integrations: Vec<Choice<Integration>> = Integration::ALL
            .into_iter()
            .map(|value| Choice {
                value,
                label: value.label().into(),
                selected: value == integration,
                is_default: value == Integration::default(),
                blocked: (value != Integration::PullRequest)
                    .then(|| no_pull_request.clone())
                    .flatten(),
            })
            .collect();

        let allowed = rules.allowed_methods(target, integration == Integration::PullRequest);
        let default_method = Method::ALL.into_iter().find(|m| allowed.contains(m));
        let method = self.method.or(default_method);
        let methods = if integration == Integration::Direct {
            Vec::new()
        } else {
            if method.is_none() {
                problems.push("ルールが許すマージの方法がない".into());
            }
            Method::ALL
                .into_iter()
                .map(|value| Choice {
                    value,
                    label: value.label().into(),
                    selected: Some(value) == method,
                    is_default: Some(value) == default_method,
                    blocked: (!allowed.contains(&value))
                        .then(|| format!("{target} への方法として許されていない")),
                })
                .collect()
        };
        problems.extend(selected_problem(&integrations));
        problems.extend(selected_problem(&methods));
        Some(Plan {
            integration,
            target: target.to_string(),
            method: method.filter(|_| integration != Integration::Direct),
            integrations,
            targets,
            methods,
            problems,
        })
    }
}

/// 選んだものが選べないものなら、その説明
fn selected_problem<T>(choices: &[Choice<T>]) -> Option<String> {
    let choice = choices.iter().find(|c| c.selected)?;
    let reason = choice.blocked.as_ref()?;
    Some(format!("「{}」は選べない（{reason}）", choice.label))
}

impl Plan {
    /// 1 行の説明
    pub fn summary(&self) -> String {
        let target = &self.target;
        let method = self.method.map_or("方法なし", Method::label);
        match self.integration {
            Integration::PullRequest => format!("{target} へ PR（{method}）"),
            Integration::Merge => format!("{target} へ PR なしでマージ（{method}）"),
            Integration::Direct => format!("{target} へ直接コミット"),
        }
    }

    /// Claude Code に渡す文
    pub fn describe(&self) -> String {
        if self.problems.is_empty() {
            return self.summary();
        }
        format!(
            "{}\n  注意: いまの GitHub のルールに合わない。{}。どうするかを利用者に確かめる",
            self.summary(),
            self.problems.join("、")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github_rules::test_rules;

    fn selected<T: Clone>(choices: &[Choice<T>]) -> T {
        choices.iter().find(|c| c.selected).unwrap().value.clone()
    }

    #[test]
    fn defaults_to_pull_request_and_merge_commit() {
        let rules = test_rules(&["merge", "squash", "rebase"], &[("main", "[]")]);
        let plan = Workflow::default().plan(&rules).unwrap();
        assert_eq!(plan.summary(), "main へ PR（マージコミット）");
        assert!(plan.problems.is_empty());
        // ルールがなければ、どれも選べる
        assert!(plan.integrations.iter().all(|c| c.blocked.is_none()));
        assert!(plan.methods.iter().all(|c| c.blocked.is_none()));
    }

    #[test]
    fn default_method_follows_the_rules() {
        let rules = test_rules(&["squash", "rebase"], &[("main", "[]")]);
        let plan = Workflow::default().plan(&rules).unwrap();
        assert_eq!(selected(&plan.methods), Method::Squash);
        assert!(plan.methods[0].blocked.is_some());
        assert!(plan.problems.is_empty());
        // PR を使わないマージは手元で行うので、リポジトリの PR の設定には縛られない
        let local = Workflow {
            integration: Some(Integration::Merge),
            ..Workflow::default()
        };
        assert_eq!(
            local.plan(&rules).unwrap().summary(),
            "main へ PR なしでマージ（マージコミット）"
        );
    }

    #[test]
    fn branch_rules_narrow_the_choices() {
        let rules = test_rules(
            &["merge", "squash", "rebase"],
            &[
                (
                    "main",
                    r#"[{"type":"pull_request","parameters":{"allowed_merge_methods":["merge","rebase"]}},
                    {"type":"required_linear_history"}]"#,
                ),
                ("develop", "[]"),
            ],
        );
        let plan = Workflow::default().plan(&rules).unwrap();
        // マージコミットは、許す方法に入っていても、履歴を一直線にするルールでは使えない
        assert_eq!(selected(&plan.methods), Method::Rebase);
        assert!(plan.integrations[1..].iter().all(|c| c.blocked.is_some()));
        // ルールはマージ先ごとに見る
        let develop = Workflow {
            integration: Some(Integration::Direct),
            target: Some("develop".into()),
            method: None,
        };
        let plan = develop.plan(&rules).unwrap();
        assert_eq!(plan.describe(), "develop へ直接コミット");
        assert!(plan.methods.is_empty());
    }

    #[test]
    fn required_checks_and_restrictions_need_a_pull_request() {
        for rule in [
            r#"[{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"ci"}]}}]"#,
            r#"[{"type":"update"}]"#,
            r#"[{"type":"merge_queue"}]"#,
        ] {
            let rules = test_rules(&["merge"], &[("main", rule)]);
            let plan = Workflow::default().plan(&rules).unwrap();
            assert!(plan.integrations[1].blocked.is_some(), "{rule}");
            assert!(plan.integrations[2].blocked.is_some(), "{rule}");
        }
    }

    #[test]
    fn tells_when_a_choice_no_longer_fits() {
        let rules = test_rules(
            &["squash"],
            &[("main", r#"[{"type":"pull_request","parameters":{}}]"#)],
        );
        let old = Workflow {
            integration: Some(Integration::Merge),
            target: Some("gone".into()),
            method: Some(Method::Rebase),
        };
        let plan = old.plan(&rules).unwrap();
        // 勝手に別のものへ変えない
        assert_eq!(plan.summary(), "gone へ PR なしでマージ（rebase）");
        assert!(plan.describe().contains("gone が GitHub に見つからない"));
        let method = Workflow {
            method: Some(Method::Rebase),
            ..Workflow::default()
        };
        assert_eq!(
            method.plan(&rules).unwrap().problems,
            ["「rebase」は選べない（main への方法として許されていない）"]
        );
    }

    #[test]
    fn describes_without_rules() {
        assert_eq!(
            Workflow::default().describe(),
            "PR を使う（既定） ／ マージ先: 既定のブランチ（既定） ／ マージの方法: 使えるもののうちマージコミットを優先（既定）"
        );
        let direct = Workflow {
            integration: Some(Integration::Direct),
            target: Some("develop".into()),
            method: Some(Method::Squash),
        };
        assert_eq!(
            direct.describe(),
            "マージ先に直接コミット ／ マージ先: develop"
        );
    }
}
