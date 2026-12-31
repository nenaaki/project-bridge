//! ローカルリポジトリの状態（ブランチ・未コミットの変更・リモートとの差）。

use super::location::{Location, wsl_stopped};

/// ローカルリポジトリの状態
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalStatus {
    Ready(GitState),
    /// WSL が止まっているので、まだ見ていない
    WslStopped,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GitState {
    /// いまのブランチ（ブランチ上にいなければ None）
    pub branch: Option<String>,
    /// コミットしていない変更があるファイルの数（新しいファイルも含む）
    pub changes: usize,
    /// 追跡しているリモートのブランチより（進んでいる, 遅れている）コミットの数。最後に fetch した時点のもの
    pub ahead_behind: Option<(u32, u32)>,
}

impl LocalStatus {
    pub fn message(&self) -> String {
        match self {
            Self::Ready(state) => state.message(),
            Self::WslStopped => "WSL が止まっています（「再確認」で起動）".into(),
            Self::Error(e) => format!("確認に失敗しました: {e}"),
        }
    }
}

impl GitState {
    fn message(&self) -> String {
        let branch = self.branch.as_deref().unwrap_or("ブランチなし");
        let changes = match self.changes {
            0 => "変更なし".to_string(),
            n => format!("未コミット {n} 件"),
        };
        let remote = match self.ahead_behind {
            None => "追跡ブランチなし".to_string(),
            Some((0, 0)) => "リモートと同じ".to_string(),
            Some((ahead, 0)) => format!("{ahead} コミット進み"),
            Some((0, behind)) => format!("{behind} コミット遅れ"),
            Some((ahead, behind)) => format!("{ahead} コミット進み・{behind} コミット遅れ"),
        };
        format!("{branch} ／ {changes} ／ {remote}")
    }
}

/// `git status --porcelain=v2 --branch` の出力を読む
fn parse_status(output: &str) -> GitState {
    let mut state = GitState::default();
    for line in output.lines() {
        if let Some(head) = line.strip_prefix("# branch.head ") {
            state.branch = (head != "(detached)").then(|| head.to_string());
        } else if let Some(counts) = line.strip_prefix("# branch.ab ") {
            state.ahead_behind = counts.split_once(' ').and_then(|(ahead, behind)| {
                Some((
                    ahead.strip_prefix('+')?.parse().ok()?,
                    behind.strip_prefix('-')?.parse().ok()?,
                ))
            });
        } else if !line.starts_with('#') && !line.is_empty() {
            state.changes += 1;
        }
    }
    state
}

/// 状態を確かめる（UI スレッドでは呼ばない）。
/// `start_wsl` が false なら、止まっている WSL は起動せずに `WslStopped` を返す
pub fn check(location: &Location, start_wsl: bool) -> LocalStatus {
    if !start_wsl && wsl_stopped(location) {
        return LocalStatus::WslStopped;
    }
    match location.git(&["status", "--porcelain=v2", "--branch"]) {
        Ok(output) => LocalStatus::Ready(parse_status(&output)),
        Err(e) => LocalStatus::Error(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_git_status() {
        let state = parse_status(
            "# branch.oid 0123\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -1\n1 .M N... 100644 100644 100644 a b src/a.rs\n? new.txt\n",
        );
        assert_eq!(
            state,
            GitState {
                branch: Some("main".into()),
                changes: 2,
                ahead_behind: Some((2, 1)),
            }
        );
        assert_eq!(
            state.message(),
            "main ／ 未コミット 2 件 ／ 2 コミット進み・1 コミット遅れ"
        );
        assert_eq!(
            parse_status("# branch.oid 0123\n# branch.head (detached)\n").message(),
            "ブランチなし ／ 変更なし ／ 追跡ブランチなし"
        );
    }
}
