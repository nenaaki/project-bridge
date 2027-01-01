//! Claude Code からのツールの依頼を受けて実行する（MCP ゲートウェイの本体）。
//!
//! 依頼は中継コマンド（`project-bridge-mcp`）から名前付きパイプで届く。
//! 「いまのプロジェクト」は、Claude Code を開いているフォルダ → GitHub のリポジトリ → 案件
//! の順にたどって決める。案件に入っていないものには触れない。

mod current;
mod editors;
mod relay;
mod report;
mod settings;
mod tasks;

use std::path::Path;
use std::sync::Arc;

use async_channel::Sender;
use project_bridge::ipc::{self, Request, Response};
use serde::Deserialize;

use crate::cases::Proposal;
use crate::launch::Editor;
use crate::{backlog, github};

pub use relay::{register_command, relay_for};

/// 利用者の承認が要る依頼を、画面に渡す口
pub struct Requests {
    pub editors: Sender<Editor>,
    pub settings: Sender<Proposal>,
}

/// 依頼の渡し先と、頼んだ変更案の控え
struct Desk {
    editors: Sender<Editor>,
    settings: settings::Asked,
}

/// 待ち受けを始める。利用者の承認が要るものは `requests` に送る
pub fn start(requests: Requests) -> Result<(), String> {
    let listener = ipc::Listener::bind(&ipc::pipe_name()).map_err(|e| {
        format!("Claude Code からの接続を待ち受けられません。project-bridge がすでに起動していないか確かめてください（{e}）")
    })?;
    let desk = Arc::new(Desk {
        editors: requests.editors,
        settings: settings::Asked::new(requests.settings),
    });
    std::thread::spawn(move || listener.run(move |request| handle(request, &desk)));
    Ok(())
}

fn handle(request: Request, desk: &Desk) -> Response {
    // エディタはアプリ全体の設定なので、案件が決まらなくても扱える
    match request.tool.as_str() {
        "editors" => return editors::list(),
        "register_editor" => return editors::propose(arguments(request.arguments)?, &desk.editors),
        _ => {}
    }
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
        "propose_settings" => desk
            .settings
            .propose(&current.case, arguments(request.arguments)?),
        "settings_proposal" => Ok(desk.settings.describe(&current.case)),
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
