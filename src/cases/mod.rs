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

mod case;
mod change;
mod collection;
mod file;
mod usage;
mod workflow;

pub use case::{
    Case, Link, ProjectLink, ProjectRef, RepoRef, RepoWorkflow, Report, ReportBasis, ShareLink,
};
pub use change::{Answer, Change, Item, Outcome, Proposal, UsageEdit};
pub use collection::Cases;
pub use file::{load, load_or_migrate, save};
pub use usage::{Audience, Purpose, Usage};
#[cfg(test)]
pub use workflow::Integration;
pub use workflow::{Choice, Plan, Workflow};
