//! Claude Code からのツールの依頼を受けて実行する（MCP ゲートウェイの本体）。
//!
//! 依頼は中継コマンド（`project-bridge-mcp`）から名前付きパイプで届く。
//! 「いまのプロジェクト」は、Claude Code を開いているフォルダ → GitHub のリポジトリ → 案件
//! の順にたどって決める。案件に入っていないものには触れない。

mod current;
mod relay;
mod report;
mod tasks;

use std::path::Path;

use project_bridge::ipc::{self, Request, Response};
use serde::Deserialize;

use crate::{backlog, github};

pub use relay::{register_command, relay_for};

/// 待ち受けを始める
pub fn start() -> Result<(), String> {
    let listener = ipc::Listener::bind(&ipc::pipe_name()).map_err(|e| {
        format!("Claude Code からの接続を待ち受けられません。project-bridge がすでに起動していないか確かめてください（{e}）")
    })?;
    std::thread::spawn(move || listener.run(handle));
    Ok(())
}

fn handle(request: Request) -> Response {
    let current = current::find(Path::new(&request.folder))?;
    match request.tool.as_str() {
        "current_project" => Ok(current.describe()),
        "project_status" => Ok(current.status()),
        "backlog_issues" => {
            let options = arguments(request.arguments)?;
            current.for_each_project(|project| backlog::issues::list(project, &options))
        }
        "backlog_issue" => {
            let IssueArguments { key } = arguments(request.arguments)?;
            current.issue(&key)
        }
        "github_issues" => {
            let options = arguments(request.arguments)?;
            current.for_each_issue_repo(|repo| github::issues::list(&repo.full_name, &options))
        }
        "github_issue" => {
            let GithubIssueArguments { number, repo } = arguments(request.arguments)?;
            let repo = current.issue_repo(repo.as_deref())?;
            github::issues::detail(&repo.full_name, number)
        }
        tool => Err(format!("{tool} というツールはありません")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueArguments {
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GithubIssueArguments {
    number: u64,
    /// `owner/name`。タスク管理に使うリポジトリが 1 つなら省ける
    repo: Option<String>,
}

fn arguments<T: for<'a> Deserialize<'a>>(value: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("引数が正しくありません（{e}）"))
}
