//! Claude Code から MCP サーバーとして起動される中継コマンド。
//!
//! MCP のやり取りは標準入出力で行い、ツールの実行は常駐している project-bridge に名前付きパイプで頼む。
//! 動いていなければ、ツールが呼ばれたときに起動する。認証情報はここでは扱わない。

use std::io;

use project_bridge::instance;
use project_bridge::ipc::{self, Request};
use project_bridge::mcp;

/// Claude Code を開いているフォルダ。
/// WSL から呼ばれたときは環境変数が渡らないので、いまのフォルダ（`\\wsl.localhost\...`）を使う
fn project_folder() -> String {
    std::env::var("CLAUDE_PROJECT_DIR")
        .ok()
        .filter(|folder| !folder.is_empty())
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|folder| folder.to_string_lossy().into_owned())
        })
        .unwrap_or_default()
}

fn main() -> io::Result<()> {
    let (pipe, folder) = (ipc::pipe_name(), project_folder());
    mcp::serve(io::stdin().lock(), io::stdout(), |tool, arguments| {
        ipc::call(
            &pipe,
            &Request {
                tool,
                arguments,
                folder: folder.clone(),
            },
            || instance::start_app(|| ipc::is_listening(&pipe)),
        )
    })
}
