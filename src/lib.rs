//! 常駐アプリ（`project-bridge`）と、Claude Code から起動される中継コマンド（`project-bridge-mcp`）の共通部分。

pub mod instance;
pub mod ipc;
pub mod mcp;

/// Windows の API に渡す、NUL で終わる UTF-16
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
