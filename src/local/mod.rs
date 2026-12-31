//! GitHub のリポジトリと、この PC にあるローカルリポジトリ（Windows・WSL）の関連付け。
//!
//! 1 つのリポジトリに、いくつでもフォルダを関連付けられる（Windows と WSL の両方にクローンがある場合など）。
//! 1 つのフォルダは、1 つのリポジトリにだけ関連付ける。
//!
//! WSL のフォルダは `\\wsl.localhost\<ディストリビューション>\...` として選ばれるので、それを見分けて
//! WSL の中の git を呼ぶ（Windows の git で開くと遅く、持ち主の確認でも止められるため）。
//! git は読み取りにだけ使い、リポジトリの中身は変えない。
//!
//! 保存先は `%APPDATA%\project-bridge\local_repos.json`。フォルダの場所は PC ごとに違うので、
//! 案件（`cases.json`）とは分ける。

mod dropped;
mod location;
mod registry;
mod remotes;
mod status;
pub mod wsl;

pub use dropped::{Folder, examine};
pub use location::{Location, wsl_stopped};
pub use registry::{LocalRepos, load, save};
pub use remotes::{identify, inspect};
#[cfg(test)]
pub use status::GitState;
pub use status::{LocalStatus, check};

/// テスト用の一時フォルダ（終わったら消す）
#[cfg(test)]
pub struct TempDir(pub std::path::PathBuf);

#[cfg(test)]
impl TempDir {
    pub fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("project-bridge-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
