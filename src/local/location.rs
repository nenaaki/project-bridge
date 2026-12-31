//! ローカルリポジトリの場所（Windows か WSL）と、そこでの git の呼び出し。

use std::path::{Path, PathBuf};
use std::process::Output;

use serde::{Deserialize, Serialize};

use super::wsl;

/// ローカルリポジトリの場所
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Location {
    Windows {
        path: String,
    },
    Wsl {
        /// ディストリビューション名（例: Ubuntu）
        distro: String,
        /// WSL の中でのパス（例: /home/user/repo）
        path: String,
    },
}

impl Location {
    /// フォルダ選択で選ばれたパスから作る
    pub fn from_path(path: &Path) -> Self {
        let text = path.to_string_lossy();
        wsl_location(&text).unwrap_or_else(|| Self::Windows {
            path: text.into_owned(),
        })
    }

    /// 同じ環境（Windows か、同じディストリビューション）の別のパス
    pub(super) fn with_path(&self, path: &str) -> Self {
        match self {
            Self::Windows { .. } => Self::Windows {
                // git は区切りを / で返す
                path: path.replace('/', "\\"),
            },
            Self::Wsl { distro, .. } => Self::Wsl {
                distro: distro.clone(),
                path: path.to_string(),
            },
        }
    }

    /// 同じ場所か（Windows のパスは大文字小文字を区別しない）
    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Windows { path: a }, Self::Windows { path: b }) => {
                a.to_lowercase() == b.to_lowercase()
            }
            _ => self == other,
        }
    }

    /// 画面に出す場所
    pub fn label(&self) -> String {
        match self {
            Self::Windows { path } => path.clone(),
            Self::Wsl { distro, path } => format!("WSL（{distro}）: {path}"),
        }
    }

    /// エクスプローラーで開くためのパス
    pub fn windows_path(&self) -> PathBuf {
        match self {
            Self::Windows { path } => path.into(),
            Self::Wsl { distro, path } => {
                format!(r"\\wsl.localhost\{distro}{}", path.replace('/', "\\")).into()
            }
        }
    }

    /// この場所で git を呼び、標準出力を返す（UI スレッドでは呼ばない）
    pub fn git(&self, args: &[&str]) -> Result<String, String> {
        wsl::succeeded(self.git_output(args)?)
    }

    /// この場所で `git grep` を呼ぶ。見つからなければ空を返す
    pub fn git_grep(&self, args: &[&str]) -> Result<String, String> {
        // 日本語のファイル名を \343 のような形にせず、そのまま出させる
        let mut full = vec!["-c", "core.quotePath=false", "grep", "--no-color"];
        full.extend(args);
        let output = self.git_output(&full)?;
        // git grep は、見つからないと何も出さずに 1 で終わる
        if output.status.code() == Some(1) && output.stderr.is_empty() {
            return Ok(String::new());
        }
        wsl::succeeded(output)
    }

    fn git_output(&self, args: &[&str]) -> Result<Output, String> {
        let (program, mut full) = match self {
            Self::Windows { path } => ("git", vec!["-C", path]),
            // --exec はシェルを通さないので、パスに記号があってもそのまま渡る
            Self::Wsl { distro, path } => (
                "wsl",
                vec!["-d", distro, "--cd", "/", "--exec", "git", "-C", path],
            ),
        };
        // 状態を見るだけなので、作業中の git とぶつかるロックを取らせない
        full.push("--no-optional-locks");
        full.extend(args);
        wsl::output(program, &full)
    }
}

/// `\\wsl.localhost\Ubuntu\home\...` か `\\wsl$\Ubuntu\home\...` を読む
fn wsl_location(text: &str) -> Option<Location> {
    let (host, rest) = text.strip_prefix(r"\\")?.split_once('\\')?;
    if !host.eq_ignore_ascii_case("wsl.localhost") && !host.eq_ignore_ascii_case("wsl$") {
        return None;
    }
    let (distro, path) = rest.split_once('\\').unwrap_or((rest, ""));
    (!distro.is_empty()).then(|| Location::Wsl {
        distro: distro.to_string(),
        path: format!("/{}", path.trim_end_matches('\\').replace('\\', "/")),
    })
}

/// WSL の中の場所で、その WSL が止まっているか（UI スレッドでは呼ばない）
pub fn wsl_stopped(location: &Location) -> bool {
    matches!(location, Location::Wsl { distro, .. } if !wsl::running(distro))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl(path: &str) -> Location {
        Location::Wsl {
            distro: "Ubuntu".into(),
            path: path.into(),
        }
    }

    fn windows(path: &str) -> Location {
        Location::Windows { path: path.into() }
    }

    #[test]
    fn tells_wsl_folders_from_windows_folders() {
        let from = |path: &str| Location::from_path(Path::new(path));
        assert_eq!(
            from(r"\\wsl.localhost\Ubuntu\home\user\my repo"),
            wsl("/home/user/my repo")
        );
        assert_eq!(from(r"\\WSL$\Ubuntu\srv\app\"), wsl("/srv/app"));
        assert_eq!(from(r"\\wsl.localhost\Ubuntu"), wsl("/"));
        assert_eq!(from(r"C:\work\app"), windows(r"C:\work\app"));
        assert_eq!(from(r"\\server\share\app"), windows(r"\\server\share\app"));
        assert_eq!(
            wsl("/home/user/app").windows_path(),
            Path::new(r"\\wsl.localhost\Ubuntu\home\user\app")
        );
    }
}
