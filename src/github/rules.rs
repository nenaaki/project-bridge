//! GitHub のブランチと PR のルールを読む（既定のマージ先・PR が必須か・マージの方法など）。
//!
//! **読み取り専用。** ルールを書き換える処理は、ここにもほかの場所にも作らない。
//! GitHub への問い合わせは、読み取りしかできない `api.rs` を通す。
//!
//! ルールの置き場所は 2 つあり、両方を合わせて 1 つのブランチのルールとする。
//! - ルールセット … REST の `rules/branches/<ブランチ>`。読み取り権限で読める
//! - 従来のブランチ保護 … GraphQL。`branchProtectionRule` は管理者だけが読めるので、
//!   読めなければ、誰でも読める `refUpdateRule` を使う
//!
//! 確かめられなかったものを「ルールなし」とは扱わない。

use serde::{Deserialize, Serialize};

use super::api::{PLAN_LIMIT, encode, get, query};

/// マージ先を数える、マージ済みの PR の数（`REPO_QUERY` の `last` と合わせる）
const RECENT_PULLS: usize = 30;
/// 既定のブランチのほかに、ルールを調べるブランチの数の上限
const OTHER_BRANCHES: usize = 2;
/// 必須のチェックの名前を出す数の上限
const CHECK_LIMIT: usize = 10;

const REPO_QUERY: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){\
nameWithOwner mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed deleteBranchOnMerge \
defaultBranchRef{name} \
develop:ref(qualifiedName:\"refs/heads/develop\"){name} \
development:ref(qualifiedName:\"refs/heads/development\"){name} \
dev:ref(qualifiedName:\"refs/heads/dev\"){name} \
staging:ref(qualifiedName:\"refs/heads/staging\"){name} \
contributingGuidelines{url} pullRequestTemplates{filename} \
githubOwners:object(expression:\"HEAD:.github/CODEOWNERS\"){__typename} \
rootOwners:object(expression:\"HEAD:CODEOWNERS\"){__typename} \
docsOwners:object(expression:\"HEAD:docs/CODEOWNERS\"){__typename} \
pullRequests(last:30,states:MERGED){nodes{baseRefName}}}}";

const BRANCH_QUERY: &str = "query($owner:String!,$name:String!,$branch:String!){\
repository(owner:$owner,name:$name){ref(qualifiedName:$branch){\
branchProtectionRule{requiresApprovingReviews requiredApprovingReviewCount requiresCodeOwnerReviews \
dismissesStaleReviews requireLastPushApproval requiresConversationResolution requiresStatusChecks \
requiredStatusCheckContexts requiresStrictStatusChecks requiresLinearHistory requiresCommitSignatures \
restrictsPushes allowsForcePushes allowsDeletions lockBranch} \
refUpdateRule{requiredApprovingReviewCount requiresCodeOwnerReviews requiresConversationResolution \
requiredStatusCheckContexts requiresLinearHistory requiresSignatures allowsForcePushes allowsDeletions}}}}";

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

/// リポジトリのルール
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRules {
    /// 既定のブランチ（PR を作るときの、既定のマージ先）。空のリポジトリにはない
    default_branch: Option<String>,
    /// 最近の PR のマージ先と数（多い順）
    merged_into: Vec<(String, usize)>,
    /// マージを集めることの多い名前（develop など）のブランチのうち、あるもの。PR がまだなくても調べる
    common: Vec<String>,
    /// 使えるマージの方法
    methods: Vec<&'static str>,
    auto_merge: bool,
    delete_branch: bool,
    contributing: Option<String>,
    templates: Vec<String>,
    code_owners: Option<&'static str>,
    /// 先頭は既定のブランチ
    branches: Vec<BranchRules>,
}

/// ブランチ 1 つのルール
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct BranchRules {
    name: String,
    pull_request: Option<PullRequestRule>,
    /// GitHub にないブランチ（消したブランチなど）
    not_found: bool,
    /// ルールの仕組みそのものを使えない理由
    unavailable: Option<&'static str>,
    /// 従来の保護はあるが、PR が必須かを読む権限がない
    pull_request_unknown: bool,
    checks: Vec<String>,
    /// マージの前に、マージ先の最新を取り込む必要がある
    strict_checks: bool,
    /// そのほかのルールの説明
    others: Vec<String>,
    /// 読めなかった理由
    missing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct PullRequestRule {
    approvals: u32,
    code_owner: bool,
    dismiss_stale: bool,
    last_push: bool,
    /// このブランチで許すマージの方法（決まりがなければ None）
    methods: Option<Vec<String>>,
}

/// 詳細のひとまとまり（見出しと、項目・内容の組）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub rows: Vec<(&'static str, String)>,
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

#[derive(Deserialize)]
struct Exists {}

#[derive(Deserialize)]
struct Guidelines {
    url: String,
}

#[derive(Deserialize)]
struct Template {
    filename: String,
}

#[derive(Deserialize)]
struct Pulls {
    nodes: Vec<Pull>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    base_ref_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRepo {
    name_with_owner: String,
    merge_commit_allowed: bool,
    squash_merge_allowed: bool,
    rebase_merge_allowed: bool,
    auto_merge_allowed: bool,
    delete_branch_on_merge: bool,
    default_branch_ref: Option<Name>,
    develop: Option<Name>,
    development: Option<Name>,
    dev: Option<Name>,
    staging: Option<Name>,
    contributing_guidelines: Option<Guidelines>,
    pull_request_templates: Option<Vec<Template>>,
    github_owners: Option<Exists>,
    root_owners: Option<Exists>,
    docs_owners: Option<Exists>,
    pull_requests: Pulls,
}

#[derive(Deserialize)]
struct RawBranch {
    #[serde(rename = "ref")]
    branch: Option<Protections>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Protections {
    branch_protection_rule: Option<Protection>,
    ref_update_rule: Option<Protection>,
}

/// 従来のブランチ保護。`refUpdateRule` には一部の項目しかない
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Protection {
    /// `branchProtectionRule` だけにある
    requires_approving_reviews: Option<bool>,
    required_approving_review_count: Option<u32>,
    requires_code_owner_reviews: bool,
    #[serde(default)]
    dismisses_stale_reviews: bool,
    #[serde(default)]
    require_last_push_approval: bool,
    requires_conversation_resolution: bool,
    requires_status_checks: Option<bool>,
    required_status_check_contexts: Option<Vec<Option<String>>>,
    #[serde(default)]
    requires_strict_status_checks: bool,
    requires_linear_history: bool,
    #[serde(alias = "requiresCommitSignatures")]
    requires_signatures: bool,
    #[serde(default)]
    restricts_pushes: bool,
    allows_force_pushes: bool,
    allows_deletions: bool,
    #[serde(default)]
    lock_branch: bool,
}

/// ルールセットのルール 1 つ
#[derive(Deserialize)]
struct Rule {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    parameters: Parameters,
}

/// ルールの中身のうち、使う項目だけ
#[derive(Deserialize, Default)]
#[serde(default)]
struct Parameters {
    required_approving_review_count: u32,
    require_code_owner_review: bool,
    dismiss_stale_reviews_on_push: bool,
    require_last_push_approval: bool,
    required_review_thread_resolution: bool,
    allowed_merge_methods: Option<Vec<String>>,
    required_status_checks: Vec<Check>,
    strict_required_status_checks_policy: bool,
}

#[derive(Deserialize)]
struct Check {
    context: String,
}

/// リポジトリのルールを読む（UI スレッドでは呼ばない）。
/// `target` は、運用で選んであるマージ先（ルールを必ず調べる）
pub fn read(full_name: &str, target: Option<&str>) -> Result<RepoRules, String> {
    let (owner, name) = full_name
        .split_once('/')
        .ok_or("リポジトリの名前が正しくありません")?;
    let raw: RawRepo = query(REPO_QUERY, &[("owner", owner), ("name", name)])?;
    // 名前が変わっていても、新しい名前で続きを読む
    let full_name = raw.name_with_owner.clone();
    let mut rules = RepoRules::from(raw);
    rules.branches = rules
        .branches_to_read(target)
        .iter()
        .map(|branch| read_branch(&full_name, branch))
        .filter(|branch| !branch.not_found)
        .collect();
    Ok(rules)
}

fn read_branch(full_name: &str, branch: &str) -> BranchRules {
    let (owner, name) = full_name.split_once('/').unwrap_or((full_name, ""));
    let (sets, protections) = std::thread::scope(|scope| {
        let sets = scope.spawn(|| {
            get::<Rule>(&format!(
                "repos/{full_name}/rules/branches/{}",
                encode(branch)
            ))
        });
        let reference = format!("refs/heads/{branch}");
        let protections = query::<RawBranch>(
            BRANCH_QUERY,
            &[("owner", owner), ("name", name), ("branch", &reference)],
        );
        let sets = sets.join().unwrap_or_else(|_| Err("内部のエラー".into()));
        (sets, protections)
    });
    BranchRules::new(branch, sets, protections.map(|raw| raw.branch))
}

impl From<RawRepo> for RepoRules {
    fn from(raw: RawRepo) -> Self {
        let mut merged_into: Vec<(String, usize)> = Vec::new();
        for pull in raw.pull_requests.nodes {
            match merged_into
                .iter_mut()
                .find(|(name, _)| *name == pull.base_ref_name)
            {
                Some((_, count)) => *count += 1,
                None => merged_into.push((pull.base_ref_name, 1)),
            }
        }
        merged_into.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let methods = [
            (raw.merge_commit_allowed, "merge"),
            (raw.squash_merge_allowed, "squash"),
            (raw.rebase_merge_allowed, "rebase"),
        ];
        // GitHub が使うのは、この順で最初に見つかったもの
        let owners = [
            (raw.github_owners, ".github/CODEOWNERS"),
            (raw.root_owners, "CODEOWNERS"),
            (raw.docs_owners, "docs/CODEOWNERS"),
        ];
        Self {
            default_branch: raw.default_branch_ref.map(|b| b.name),
            merged_into,
            common: [raw.develop, raw.development, raw.dev, raw.staging]
                .into_iter()
                .flatten()
                .map(|b| b.name)
                .collect(),
            methods: methods
                .into_iter()
                .filter_map(|(allowed, name)| allowed.then_some(name))
                .collect(),
            auto_merge: raw.auto_merge_allowed,
            delete_branch: raw.delete_branch_on_merge,
            contributing: raw.contributing_guidelines.map(|g| g.url),
            templates: raw
                .pull_request_templates
                .unwrap_or_default()
                .into_iter()
                .map(|t| t.filename)
                .collect(),
            code_owners: owners
                .into_iter()
                .find_map(|(found, path)| found.map(|_| path)),
            branches: Vec::new(),
        }
    }
}

impl BranchRules {
    fn new(
        name: &str,
        sets: Result<Vec<Rule>, String>,
        protections: Result<Option<Protections>, String>,
    ) -> Self {
        let mut rules = Self {
            name: name.to_string(),
            ..Self::default()
        };
        match sets {
            Ok(sets) => sets.into_iter().for_each(|rule| rules.add_rule(rule)),
            // このプランでは、設定が残っていてもルールは効かない
            Err(e) if e == PLAN_LIMIT => rules.unavailable = Some(PLAN_LIMIT),
            Err(e) => rules.missing.push(format!("ルールセット: {e}")),
        }
        match protections {
            Ok(protections) => {
                rules.not_found = protections.is_none();
                let Protections {
                    branch_protection_rule,
                    ref_update_rule,
                } = protections.unwrap_or_default();
                if let Some(protection) = branch_protection_rule.or(ref_update_rule) {
                    rules.add_protection(protection);
                }
            }
            Err(e) => rules.missing.push(format!("ブランチ保護: {e}")),
        }
        rules
    }

    fn add_rule(&mut self, rule: Rule) {
        let p = rule.parameters;
        match rule.kind.as_str() {
            "pull_request" => {
                self.require_pull_request(PullRequestRule {
                    approvals: p.required_approving_review_count,
                    code_owner: p.require_code_owner_review,
                    dismiss_stale: p.dismiss_stale_reviews_on_push,
                    last_push: p.require_last_push_approval,
                    methods: p.allowed_merge_methods,
                });
                if p.required_review_thread_resolution {
                    self.add_other(CONVERSATION);
                }
            }
            "required_status_checks" => {
                self.add_checks(p.required_status_checks.into_iter().map(|c| c.context));
                self.strict_checks |= p.strict_required_status_checks_policy;
            }
            kind => self.add_other(rule_label(kind)),
        }
    }

    fn add_protection(&mut self, p: Protection) {
        let approvals = p.required_approving_review_count.unwrap_or(0);
        // refUpdateRule は、PR が必須でなくても承認の数を 0 で返す
        let required = p
            .requires_approving_reviews
            .unwrap_or(approvals > 0 || p.requires_code_owner_reviews);
        if required {
            self.require_pull_request(PullRequestRule {
                approvals,
                code_owner: p.requires_code_owner_reviews,
                dismiss_stale: p.dismisses_stale_reviews,
                last_push: p.require_last_push_approval,
                methods: None,
            });
        } else if p.requires_approving_reviews.is_none() {
            self.pull_request_unknown = true;
        }
        if p.requires_status_checks != Some(false) {
            let checks = p.required_status_check_contexts.unwrap_or_default();
            self.add_checks(checks.into_iter().flatten());
            self.strict_checks |= p.requires_strict_status_checks;
        }
        let others = [
            (p.requires_conversation_resolution, CONVERSATION),
            (p.requires_linear_history, "required_linear_history"),
            (p.requires_signatures, "required_signatures"),
            (p.restricts_pushes, "update"),
            (!p.allows_force_pushes, "non_fast_forward"),
            (!p.allows_deletions, "deletion"),
            (p.lock_branch, LOCKED),
        ];
        for (on, kind) in others {
            if on {
                self.add_other(rule_label(kind));
            }
        }
    }

    /// 決まりが重なるときは、どちらも満たす必要があるので、厳しいほうにする
    fn require_pull_request(&mut self, new: PullRequestRule) {
        let rule = self.pull_request.get_or_insert_default();
        rule.approvals = rule.approvals.max(new.approvals);
        rule.code_owner |= new.code_owner;
        rule.dismiss_stale |= new.dismiss_stale;
        rule.last_push |= new.last_push;
        rule.methods = match (rule.methods.take(), new.methods) {
            (Some(mut a), Some(b)) => {
                a.retain(|method| b.contains(method));
                Some(a)
            }
            (a, b) => a.or(b),
        };
    }

    fn add_checks(&mut self, checks: impl Iterator<Item = String>) {
        for check in checks {
            if !self.checks.contains(&check) {
                self.checks.push(check);
            }
        }
    }

    fn add_other(&mut self, label: &str) {
        if !self.others.iter().any(|other| other == label) {
            self.others.push(label.to_string());
        }
    }

    fn has(&self, kind: &str) -> bool {
        self.others.iter().any(|other| other == rule_label(kind))
    }

    /// PR を使わずに変更を入れられない理由（入れられるなら None）
    fn pull_request_needed(&self) -> Option<String> {
        let name = &self.name;
        if self.pull_request.is_some() {
            Some(format!("{name} は PR が必須"))
        } else if self.pull_request_unknown || !self.missing.is_empty() {
            Some(format!("{name} で PR が必須かを確かめられない"))
        } else if !self.checks.is_empty() {
            Some(format!("{name} には必須のチェックがある"))
        } else if self.has("update") || self.has(LOCKED) {
            Some(format!("{name} は直接の更新が制限されている"))
        } else if self.has("merge_queue") || self.has("required_deployments") {
            Some(format!("{name} には PR を前提にしたルールがある"))
        } else {
            None
        }
    }

    fn pull_request_text(&self) -> String {
        let Some(rule) = &self.pull_request else {
            return if self.pull_request_unknown {
                "必須かどうかは、いまの権限では読めない".into()
            } else if self.missing.is_empty() {
                "必須ではない".into()
            } else {
                "確かめられない".into()
            };
        };
        let mut text = format!("必須（承認 {} 件）", rule.approvals);
        let details = [
            (rule.code_owner, "コードオーナーの承認が要る"),
            (rule.dismiss_stale, "push すると前の承認は無効になる"),
            (rule.last_push, "最後に push した人以外の承認が要る"),
        ];
        for (_, detail) in details.iter().filter(|(on, _)| *on) {
            text.push_str(&format!("、{detail}"));
        }
        text
    }

    fn rows(&self) -> Vec<(&'static str, String)> {
        let mut rows = vec![("PR", self.pull_request_text())];
        let methods = self.pull_request.as_ref().and_then(|p| p.methods.as_ref());
        if let Some(methods) = methods {
            let methods: Vec<&str> = methods.iter().map(String::as_str).collect();
            rows.push(("許すマージの方法", method_names(&methods)));
        }
        if !self.checks.is_empty() {
            let shown = &self.checks[..self.checks.len().min(CHECK_LIMIT)];
            let mut text = format!("{} 件: {}", self.checks.len(), shown.join("、"));
            if self.checks.len() > CHECK_LIMIT {
                text.push_str(&format!(" ほか {} 件", self.checks.len() - CHECK_LIMIT));
            }
            if self.strict_checks {
                text.push_str("（マージ先の最新を取り込んでおく必要がある）");
            }
            rows.push(("必須のチェック", text));
        }
        if !self.others.is_empty() {
            rows.push(("そのほか", self.others.join("、")));
        }
        if let Some(reason) = self.unavailable {
            rows.push(("補足", reason.into()));
        }
        if !self.missing.is_empty() {
            rows.push(("取れなかった", self.missing.join(" ／ ")));
        }
        rows
    }
}

const LOCKED: &str = "ブランチは読み取り専用";
const CONVERSATION: &str = "レビューの会話をすべて解決してからマージする";

/// ルールの種類の説明（知らないものは、そのまま返す）
fn rule_label(kind: &str) -> &str {
    match kind {
        "creation" => "ブランチの作成を制限",
        "update" => "ブランチの直接の更新を制限",
        "deletion" => "ブランチの削除を制限",
        "non_fast_forward" => "force push を制限",
        "required_linear_history" => "マージコミットを入れない（履歴を一直線にする）",
        "required_signatures" => "コミットの署名が必須",
        "required_deployments" => "決まった環境へのデプロイが必須",
        "merge_queue" => "マージキューを使う",
        "commit_message_pattern" => "コミットメッセージの形に決まりがある",
        "commit_author_email_pattern" => "コミットの作成者のメールアドレスに決まりがある",
        "committer_email_pattern" => "コミットした人のメールアドレスに決まりがある",
        "branch_name_pattern" => "ブランチの名前に決まりがある",
        "code_scanning" => "コードスキャンの結果が必須",
        "copilot_code_review" => "Copilot のレビューを自動で頼む",
        kind => kind,
    }
}

fn method_names(methods: &[&str]) -> String {
    let names: Vec<&str> = methods
        .iter()
        .map(|method| match *method {
            "merge" => "マージコミット",
            "squash" => "squash",
            "rebase" => "rebase",
            other => other,
        })
        .collect();
    if names.is_empty() {
        "なし".into()
    } else {
        names.join("、")
    }
}

impl RepoRules {
    pub fn default_branch(&self) -> Option<&str> {
        self.default_branch.as_deref()
    }

    /// マージ先に選べるブランチ（先頭は既定のブランチ）
    pub fn targets(&self) -> impl Iterator<Item = &str> {
        self.branches.iter().map(|b| b.name.as_str())
    }

    /// `target` に、PR を使わずに変更を入れられない理由（入れられるなら None）
    pub fn pull_request_needed(&self, target: &str) -> Option<String> {
        match self.branches.iter().find(|b| b.name == target) {
            Some(branch) => branch.pull_request_needed(),
            None => Some(format!("{target} のルールを確かめられない")),
        }
    }

    /// `target` へのマージに使える方法。リポジトリの設定は、PR のマージだけを縛る
    pub fn allowed_methods(&self, target: &str, pull_request: bool) -> Vec<Method> {
        let branch = self.branches.iter().find(|b| b.name == target);
        let linear = branch.is_some_and(|b| b.has("required_linear_history"));
        let by_branch = branch
            .and_then(|b| b.pull_request.as_ref())
            .and_then(|rule| rule.methods.as_ref());
        let listed = |names: &[&str], method| {
            names
                .iter()
                .any(|name| Method::from_api(name) == Some(method))
        };
        Method::ALL
            .into_iter()
            .filter(|&method| {
                let by_pull_request = listed(&self.methods, method)
                    && by_branch.is_none_or(|names| {
                        names
                            .iter()
                            .any(|name| Method::from_api(name) == Some(method))
                    });
                (!linear || method != Method::Merge) && (!pull_request || by_pull_request)
            })
            .collect()
    }

    /// ルールを読むブランチ。既定のブランチ、運用で選んであるマージ先、
    /// 最近の PR で 2 回以上マージ先になったもの、マージを集めることの多い名前のもの
    fn branches_to_read(&self, target: Option<&str>) -> Vec<String> {
        let others = self
            .merged_into
            .iter()
            .filter(|(name, count)| *count > 1 && Some(name) != self.default_branch.as_ref())
            .map(|(name, _)| name.as_str());
        let names = self
            .default_branch()
            .into_iter()
            .chain(target)
            .chain(others.take(OTHER_BRANCHES))
            .chain(self.common.iter().map(String::as_str));
        let mut branches: Vec<String> = Vec::new();
        for name in names {
            if !branches.iter().any(|b| b == name) {
                branches.push(name.to_string());
            }
        }
        branches
    }

    /// 折りたたんでいるときに出す 1 行
    pub fn summary(&self) -> String {
        let Some(default) = &self.default_branch else {
            return "まだブランチがない".into();
        };
        let mut parts = vec![format!("既定のマージ先 {default}")];
        // 既定と違うブランチに多くマージしているなら、それも出す
        if let Some((name, _)) = self.merged_into.first()
            && name != default
        {
            parts.push(format!("最近の PR は {name} が多い"));
        }
        if let Some(branch) = self.branches.first() {
            parts.push(match &branch.pull_request {
                Some(rule) => format!("PR 必須（承認 {} 件）", rule.approvals),
                None => format!("PR: {}", branch.pull_request_text()),
            });
            if !branch.checks.is_empty() {
                parts.push(format!("必須のチェック {} 件", branch.checks.len()));
            }
        }
        parts.join(" ・ ")
    }

    /// 詳細。画面と MCP の返事で同じものを使う
    pub fn details(&self) -> Vec<Group> {
        let yes_no = |on: bool, yes: &str, no: &str| if on { yes } else { no }.to_string();
        let merged = if self.merged_into.is_empty() {
            "マージ済みの PR はまだない".to_string()
        } else {
            let counts: Vec<String> = self
                .merged_into
                .iter()
                .map(|(name, count)| format!("{name} {count} 件"))
                .collect();
            format!("{}（最近の {RECENT_PULLS} 件まで）", counts.join("、"))
        };
        let mut groups = vec![Group {
            title: "マージ".into(),
            rows: vec![
                (
                    "既定のマージ先",
                    self.default_branch
                        .clone()
                        .unwrap_or_else(|| "まだブランチがない".into()),
                ),
                ("実際のマージ先", merged),
                ("マージの方法", method_names(&self.methods)),
                (
                    "マージ後のブランチ",
                    yes_no(self.delete_branch, "自動で消す", "自動では消さない"),
                ),
                ("自動マージ", yes_no(self.auto_merge, "使える", "使えない")),
            ],
        }];
        groups.extend(self.branches.iter().map(|branch| Group {
            title: format!("{} のルール", branch.name),
            rows: branch.rows(),
        }));
        let or_none = |text: Option<String>| text.unwrap_or_else(|| "なし".into());
        groups.push(Group {
            title: "ルールの文書".into(),
            rows: vec![
                (
                    "CONTRIBUTING",
                    or_none(
                        self.contributing
                            .as_ref()
                            .map(|url| url.trim_start_matches("https://github.com/").to_string()),
                    ),
                ),
                (
                    "PR のテンプレート",
                    or_none((!self.templates.is_empty()).then(|| self.templates.join("、"))),
                ),
                ("CODEOWNERS", or_none(self.code_owners.map(str::to_string))),
            ],
        });
        groups
    }

    /// MCP の返事にする
    pub fn describe(&self) -> String {
        let mut lines = Vec::new();
        for group in self.details() {
            lines.push(format!("{}:", group.title));
            lines.extend(
                group
                    .rows
                    .iter()
                    .map(|(label, text)| format!("- {label}: {text}")),
            );
        }
        lines.push("（ルールの例外にできる人がいるかは、確かめていない）".into());
        lines.join("\n")
    }
}

/// テスト用のルール。ブランチの名前と、ルールセットの応答から作る（先頭が既定のブランチ）
#[cfg(test)]
pub fn test_rules(methods: &[&'static str], branches: &[(&str, &str)]) -> RepoRules {
    RepoRules {
        default_branch: branches.first().map(|(name, _)| name.to_string()),
        merged_into: Vec::new(),
        common: Vec::new(),
        methods: methods.to_vec(),
        auto_merge: false,
        delete_branch: false,
        contributing: None,
        templates: Vec::new(),
        code_owners: None,
        branches: branches
            .iter()
            .map(|(name, sets)| {
                BranchRules::new(
                    name,
                    crate::github::api::parse_pages(sets),
                    Ok(Some(Protections::default())),
                )
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::api::{parse_pages, parse_repository};

    fn repo(default: &str, bases: &[&str]) -> RepoRules {
        let nodes: Vec<_> = bases
            .iter()
            .map(|b| serde_json::json!({"baseRefName": b}))
            .collect();
        let body = serde_json::json!({"data": {"repository": {
            "nameWithOwner": "example/app",
            "mergeCommitAllowed": false, "squashMergeAllowed": true, "rebaseMergeAllowed": false,
            "autoMergeAllowed": true, "deleteBranchOnMerge": true,
            "defaultBranchRef": {"name": default},
            "contributingGuidelines": {"url": "https://github.com/example/app/blob/main/CONTRIBUTING.md"},
            "pullRequestTemplates": [],
            "githubOwners": null, "rootOwners": {"__typename": "Blob"}, "docsOwners": null,
            "pullRequests": {"nodes": nodes},
        }}});
        parse_repository::<RawRepo>(&body.to_string())
            .unwrap()
            .into()
    }

    fn sets(json: &str) -> Result<Vec<Rule>, String> {
        parse_pages(json)
    }

    fn protections(json: &str) -> Result<Option<Protections>, String> {
        let body = format!(r#"{{"data":{{"repository":{{"ref":{json}}}}}}}"#);
        parse_repository::<RawBranch>(&body).map(|raw| raw.branch)
    }

    const NO_PROTECTION: &str = r#"{"branchProtectionRule":null,"refUpdateRule":null}"#;

    /// 書き換える問い合わせを送らない（利用者が禁じている）
    #[test]
    fn only_queries() {
        for text in [REPO_QUERY, BRANCH_QUERY] {
            assert!(text.starts_with("query("));
            assert!(!text.contains("mutation"));
        }
    }
    #[test]
    fn finds_where_pulls_are_merged() {
        let rules = repo(
            "main",
            &["develop", "main", "develop", "topic", "develop", "main"],
        );
        assert_eq!(rules.merged_into[0], ("develop".to_string(), 3));
        // 1 回だけのブランチは調べない
        assert_eq!(rules.branches_to_read(None), ["main", "develop"]);
        // 選んであるマージ先は必ず調べ、同じものは 1 回にする
        assert_eq!(
            rules.branches_to_read(Some("topic")),
            ["main", "topic", "develop"]
        );
        assert!(rules.summary().contains("既定のマージ先 main"));
        assert!(rules.summary().contains("最近の PR は develop が多い"));
        let text = rules.describe();
        assert!(text.contains("実際のマージ先: develop 3 件、main 2 件、topic 1 件"));
        assert!(text.contains("マージの方法: squash\n"));
        assert!(text.contains("CODEOWNERS: CODEOWNERS"));
        assert!(text.contains("PR のテンプレート: なし"));
    }

    #[test]
    fn combines_rule_sets_strictly() {
        let rules = BranchRules::new(
            "main",
            // ページが分かれると、配列が続けて並ぶ
            sets(
                r#"[{"type":"deletion"},{"type":"pull_request","parameters":{"required_approving_review_count":1,
                "allowed_merge_methods":["merge","squash"],"required_reviewers":[]}},{"type":"new_rule"}]
                [{"type":"deletion"},{"type":"pull_request","parameters":{"required_approving_review_count":2,
                "require_code_owner_review":true,"allowed_merge_methods":["squash","rebase"]}},
                {"type":"required_status_checks","parameters":{"strict_required_status_checks_policy":true,
                "required_status_checks":[{"context":"test","integration_id":1}]}}]"#,
            ),
            protections(NO_PROTECTION),
        );
        assert_eq!(
            rules.rows(),
            [
                (
                    "PR",
                    "必須（承認 2 件）、コードオーナーの承認が要る".to_string()
                ),
                ("許すマージの方法", "squash".to_string()),
                (
                    "必須のチェック",
                    "1 件: test（マージ先の最新を取り込んでおく必要がある）".to_string()
                ),
                ("そのほか", "ブランチの削除を制限、new_rule".to_string()),
            ]
        );
    }

    #[test]
    fn reads_protection_with_what_the_permission_allows() {
        let reader = |count: &str, owner: bool| {
            let json = format!(
                r#"{{"branchProtectionRule":null,"refUpdateRule":{{"requiredApprovingReviewCount":{count},
                "requiresCodeOwnerReviews":{owner},"requiresConversationResolution":false,
                "requiredStatusCheckContexts":["ci",null],"requiresLinearHistory":false,"requiresSignatures":false,
                "allowsForcePushes":false,"allowsDeletions":true}}}}"#
            );
            BranchRules::new("main", Ok(Vec::new()), protections(&json))
        };
        assert_eq!(reader("1", false).pull_request_text(), "必須（承認 1 件）");
        assert_eq!(reader("1", false).checks, ["ci"]);
        assert_eq!(reader("1", false).others, ["force push を制限"]);
        assert!(reader("0", true).pull_request.is_some());
        // 0 は、必須でないときにも返る
        assert!(reader("0", false).pull_request_text().contains("読めない"));

        let admin = |required: bool| {
            let json = format!(
                r#"{{"branchProtectionRule":{{"requiresApprovingReviews":{required},"requiredApprovingReviewCount":0,
                "requiresCodeOwnerReviews":false,"dismissesStaleReviews":false,"requireLastPushApproval":false,
                "requiresConversationResolution":false,"requiresStatusChecks":false,"requiredStatusCheckContexts":["old"],
                "requiresStrictStatusChecks":true,"requiresLinearHistory":false,"requiresCommitSignatures":true,
                "restrictsPushes":false,"allowsForcePushes":true,"allowsDeletions":true,"lockBranch":false}},"refUpdateRule":null}}"#
            );
            BranchRules::new("main", Ok(Vec::new()), protections(&json))
        };
        assert_eq!(admin(true).pull_request_text(), "必須（承認 0 件）");
        assert_eq!(admin(false).pull_request_text(), "必須ではない");
        assert!(admin(true).checks.is_empty());
        assert_eq!(admin(true).others, ["コミットの署名が必須"]);
    }

    #[test]
    fn does_not_take_failure_for_no_rules() {
        let none = BranchRules::new("main", sets("[]"), protections(NO_PROTECTION));
        assert_eq!(none.rows(), [("PR", "必須ではない".to_string())]);
        let failed = BranchRules::new("main", Err("HTTP 403".into()), protections(NO_PROTECTION));
        assert_eq!(
            failed.rows(),
            [
                ("PR", "確かめられない".to_string()),
                ("取れなかった", "ルールセット: HTTP 403".to_string()),
            ]
        );
    }

    #[test]
    fn plan_limit_means_no_rules_and_missing_branch_is_told() {
        let free = BranchRules::new("main", Err(PLAN_LIMIT.into()), protections(NO_PROTECTION));
        assert_eq!(
            free.rows(),
            [
                ("PR", "必須ではない".to_string()),
                ("補足", PLAN_LIMIT.to_string())
            ]
        );
        assert_eq!(free.pull_request_needed(), None);
        assert!(!free.not_found);
        assert!(BranchRules::new("gone", sets("[]"), protections("null")).not_found);
    }
}
