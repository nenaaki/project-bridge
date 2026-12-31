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

use std::path::{Path, PathBuf};
use std::process::Output;

use serde::{Deserialize, Serialize};

use crate::cases::RepoRef;
use crate::cli;
use crate::store;

/// 保存ファイルの形の版（形を変えたら上げて、読むときに移し替える）
const FILE_VERSION: u32 = 1;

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
    fn with_path(&self, path: &str) -> Self {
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
    fn same(&self, other: &Self) -> bool {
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
        succeeded(self.git_output(args)?)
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
        succeeded(output)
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
        output(program, &full)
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

pub fn run(program: &str, args: &[&str]) -> Result<String, String> {
    succeeded(output(program, args)?)
}

/// CLI を呼ぶ（wsl.exe のメッセージも UTF-8 で受け取る）
pub fn output(program: &str, args: &[&str]) -> Result<Output, String> {
    let mut command = cli::command(program, args);
    // wsl.exe 自身のメッセージは、指定しないと UTF-16 で出る
    command.env("WSL_UTF8", "1");
    cli::output(command).map_err(|e| e.message(program))
}

/// 成功していれば標準出力を、失敗していればその理由を返す
fn succeeded(output: Output) -> Result<String, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return Ok(stdout.into_owned());
    }
    // wsl.exe はエラーを標準出力に出すことがある
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = [stderr.trim(), stdout.trim()]
        .into_iter()
        .find(|m| !m.is_empty())
        .unwrap_or("理由は不明です");
    Err(message.to_string())
}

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

/// WSL の中の場所で、その WSL が止まっているか（UI スレッドでは呼ばない）
pub fn wsl_stopped(location: &Location) -> bool {
    matches!(location, Location::Wsl { distro, .. } if !wsl_running(distro))
}

/// ディストリビューションが動いているか（1 つも動いていないと wsl.exe は失敗を返す）
pub fn wsl_running(distro: &str) -> bool {
    run("wsl", &["--list", "--running", "--quiet"])
        .is_ok_and(|list| list.lines().any(|name| name.trim() == distro))
}

/// フォルダがあるリポジトリの一番上の場所と、そのリモート
fn open(folder: &Path) -> Result<(Location, Vec<RemoteRepo>), String> {
    let selected = Location::from_path(folder);
    let top = selected
        .git(&["rev-parse", "--show-toplevel"])
        .map_err(|e| format!("Git の作業フォルダとして開けません（{e}）"))?;
    let location = selected.with_path(top.trim_end_matches(['\r', '\n']));
    let remotes = remote_repos(&location.git(&["remote", "-v"])?);
    Ok((location, remotes))
}

/// フォルダがあるリポジトリの一番上の場所と、リモートの `owner/name`（UI スレッドでは呼ばない）
pub fn identify(folder: &Path) -> Result<(Location, Vec<String>), String> {
    let (location, remotes) = open(folder)?;
    Ok((location, remotes.into_iter().map(|r| r.name).collect()))
}

/// フォルダがあるリポジトリの一番上の場所と、`repos` のうちそのクローン元のもの（UI スレッドでは呼ばない）
pub fn find_origin<'a>(
    repos: &'a [RepoRef],
    folder: &Path,
) -> Result<(Location, Option<&'a RepoRef>), String> {
    let (location, remotes) = open(folder)?;
    Ok((location, match_remotes(repos, &remotes, github_id)))
}

/// `repos` のうち、リモートが指すもの。`id_of` は GitHub に問い合わせるので、
/// 名前で見つからないときだけ、リモートごとに 1 回呼ぶ
fn match_remotes<'a>(
    repos: &'a [RepoRef],
    remotes: &[RemoteRepo],
    id_of: impl Fn(&str) -> Option<u64>,
) -> Option<&'a RepoRef> {
    let by_name = repos.iter().find(|repo| {
        remotes
            .iter()
            .any(|r| r.name.eq_ignore_ascii_case(&repo.full_name))
    });
    by_name.or_else(|| {
        // GitHub で名前を変えたあとの古い URL かもしれないので、ID でも比べる
        let ids: Vec<u64> = remotes
            .iter()
            .filter(|r| r.on_github)
            .filter_map(|r| id_of(&r.name))
            .collect();
        repos.iter().find(|repo| ids.contains(&repo.id))
    })
}

/// 選ばれたフォルダが `repo` のクローンかを確かめ、リポジトリの一番上の場所を返す（UI スレッドでは呼ばない）
pub fn inspect(repo: &RepoRef, folder: &Path) -> Result<Location, String> {
    let (location, remotes) = open(folder)?;
    if match_remotes(std::slice::from_ref(repo), &remotes, github_id).is_some() {
        return Ok(location);
    }
    let found = if remotes.is_empty() {
        "GitHub のリモートがありません".to_string()
    } else {
        let names: Vec<&str> = remotes.iter().map(|r| r.name.as_str()).collect();
        format!("リモートは {}", names.join("、"))
    };
    Err(format!(
        "{} は {} のクローンではないようです（{found}）",
        location.label(),
        repo.full_name
    ))
}

/// GitHub でのリポジトリ ID（名前が変わっていれば、GitHub が新しいほうへ案内する）
fn github_id(full_name: &str) -> Option<u64> {
    run("gh", &["api", &format!("repos/{full_name}"), "--jq", ".id"])
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// リモートが指すリポジトリ
#[derive(Debug, PartialEq, Eq)]
struct RemoteRepo {
    /// `owner/name`
    name: String,
    /// ホストが github.com か（SSH の別名を使っていると false）
    on_github: bool,
}

/// `git remote -v` の出力から、リモートのリポジトリを重複なく取り出す
fn remote_repos(output: &str) -> Vec<RemoteRepo> {
    let mut repos = Vec::new();
    for line in output.lines() {
        let url = line.split_once('\t').map(|(_, rest)| {
            rest.trim_end_matches(" (fetch)")
                .trim_end_matches(" (push)")
        });
        if let Some(repo) = url.and_then(parse_remote_url)
            && !repos.contains(&repo)
        {
            repos.push(repo);
        }
    }
    repos
}

/// `https://github.com/o/r.git`・`ssh://git@github.com/o/r.git`・`git@github.com:o/r.git` を読む
fn parse_remote_url(url: &str) -> Option<RemoteRepo> {
    let (authority, path, scp_like) = match url.split_once("://") {
        Some((_, rest)) => {
            let (authority, path) = rest.split_once('/')?;
            (authority, path, false)
        }
        None => {
            let (authority, path) = url.split_once(':')?;
            (authority, path, true)
        }
    };
    let host = authority.rsplit('@').next()?.split(':').next()?;
    let on_github =
        host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("ssh.github.com");
    // `git@github-work:o/r.git` のように、SSH の設定で別名を付けたホストは名前だけで比べる
    // （点のあるホストは、ほかのサービスとみなす）
    if !on_github && !(scp_like && host.len() > 1 && !host.contains('.')) {
        return None;
    }
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let valid = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (valid(owner) && valid(name)).then(|| RemoteRepo {
        name: path.to_string(),
        on_github,
    })
}

/// 関連付け 1 組
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LocalLink {
    repo: RepoRef,
    location: Location,
}

/// 関連付けの全体
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalRepos {
    links: Vec<LocalLink>,
}

/// 保存ファイルの中身
#[derive(Serialize, Deserialize)]
struct LocalReposFile {
    version: u32,
    links: Vec<LocalLink>,
}

impl LocalRepos {
    /// リポジトリに関連付けた場所
    pub fn locations_of(&self, repo_id: u64) -> impl Iterator<Item = &Location> {
        self.links
            .iter()
            .filter(move |l| l.repo.id == repo_id)
            .map(|l| &l.location)
    }

    /// その場所を関連付けたリポジトリ
    pub fn repo_at(&self, location: &Location) -> Option<&RepoRef> {
        self.links
            .iter()
            .find(|l| l.location.same(location))
            .map(|l| &l.repo)
    }

    /// ローカルリポジトリのあるリポジトリ（重複することがある）
    pub fn repos(&self) -> impl Iterator<Item = &RepoRef> {
        self.links.iter().map(|l| &l.repo)
    }

    pub fn locations(&self) -> impl Iterator<Item = &Location> {
        self.links.iter().map(|l| &l.location)
    }

    /// 関連付ける。同じフォルダの古い関連付けは外す
    pub fn link(&mut self, repo: RepoRef, location: Location) {
        self.unlink(&location);
        self.links.push(LocalLink { repo, location });
    }

    /// 関連付けを外す（フォルダには触れない）
    pub fn unlink(&mut self, location: &Location) {
        self.links.retain(|l| !l.location.same(location));
    }

    fn load_from(path: &Path) -> Result<Self, String> {
        let Some(file) = store::read_json::<LocalReposFile>(path, FILE_LABEL)? else {
            return Ok(Self::default());
        };
        store::check_version(file.version, FILE_VERSION, FILE_LABEL)?;
        Ok(Self { links: file.links })
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        let file = LocalReposFile {
            version: FILE_VERSION,
            links: self.links.clone(),
        };
        store::write_json(path, FILE_LABEL, &file)
    }
}

const FILE_NAME: &str = "local_repos.json";
/// エラー文に出す、ファイルの中身の名前
const FILE_LABEL: &str = "ローカルリポジトリの関連付け";

/// 既定の保存先から読む
pub fn load() -> Result<LocalRepos, String> {
    LocalRepos::load_from(&store::path(FILE_NAME)?)
}

/// 既定の保存先に書く
pub fn save(repos: &LocalRepos) -> Result<(), String> {
    repos.save_to(&store::path(FILE_NAME)?)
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

    fn repo(id: u64, full_name: &str) -> RepoRef {
        RepoRef {
            id,
            full_name: full_name.into(),
        }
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

    #[test]
    fn reads_remote_urls() {
        let name = |url: &str| parse_remote_url(url).map(|r| (r.name, r.on_github));
        let github = Some(("example/app".to_string(), true));
        for url in [
            "https://github.com/example/app.git",
            "https://user@github.com/example/app",
            "git@github.com:example/app.git",
            "ssh://git@github.com/example/app.git",
            "ssh://git@ssh.github.com:443/example/app.git",
        ] {
            assert_eq!(name(url), github, "{url}");
        }
        assert_eq!(
            name("git@github-work:example/app.git"),
            Some(("example/app".into(), false))
        );
        for url in [
            "https://example.com/example/app.git",
            "git@example.com:example/app.git",
            "https://github.com.example.com/example/app.git",
            "https://github.com/example/app/extra",
            "C:/work/app",
            "../app",
        ] {
            assert_eq!(name(url), None, "{url}");
        }
    }

    #[test]
    fn matches_remotes_by_name_then_by_id_once() {
        let repos = [repo(1, "example/web"), repo(2, "example/new-app")];
        let asked = std::cell::RefCell::new(Vec::new());
        let find = |urls: &[&str]| {
            let remotes: Vec<RemoteRepo> = urls
                .iter()
                .filter_map(|url| parse_remote_url(url))
                .collect();
            let id_of = |name: &str| {
                asked.borrow_mut().push(name.to_string());
                (name == "example/old-app").then_some(2)
            };
            match_remotes(&repos, &remotes, id_of).map(|r| r.id)
        };
        assert_eq!(find(&["https://github.com/Example/Web.git"]), Some(1));
        // SSH の別名のホストは、GitHub に問い合わせない
        assert_eq!(find(&["git@github-work:example/other.git"]), None);
        assert!(asked.borrow().is_empty());
        // 名前が変わったリポジトリは ID で見つける。問い合わせは、リポジトリの数によらず 1 回
        assert_eq!(find(&["https://github.com/example/old-app.git"]), Some(2));
        assert_eq!(*asked.borrow(), ["example/old-app"]);
    }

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

    #[test]
    fn one_repo_can_have_many_folders_but_not_the_reverse() {
        let mut repos = LocalRepos::default();
        repos.link(repo(1, "example/app"), windows(r"C:\app"));
        repos.link(repo(1, "example/app"), wsl("/home/user/app"));
        assert_eq!(repos.locations_of(1).count(), 2);

        repos.link(repo(2, "example/fork"), windows(r"C:\app"));
        assert_eq!(
            repos.locations_of(1).collect::<Vec<_>>(),
            [&wsl("/home/user/app")]
        );
        assert_eq!(repos.locations_of(2).count(), 1);
        repos.unlink(&windows(r"C:\app"));
        assert_eq!(repos.locations().count(), 1);
    }

    /// テスト用の一時フォルダ（終わったら消す）
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("project-bridge-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saves_and_loads_file() {
        let dir = TempDir::new("local-save");
        let path = dir.0.join("sub").join(FILE_NAME);
        assert_eq!(LocalRepos::load_from(&path), Ok(LocalRepos::default()));
        let mut repos = LocalRepos::default();
        repos.link(repo(1, "example/app"), windows(r"C:\app"));
        repos.link(repo(1, "example/app"), wsl("/home/user/app"));
        repos.save_to(&path).unwrap();
        assert_eq!(LocalRepos::load_from(&path), Ok(repos));

        std::fs::write(&path, r#"{"version":99,"links":[]}"#).unwrap();
        assert!(LocalRepos::load_from(&path).is_err());
    }

    /// 作りたてのリポジトリで、フォルダの確認と状態の読み取りを通して確かめる
    fn check_new_repo(root: &Location) {
        root.git(&["init", "-q", "-b", "main"]).unwrap();
        root.git(&[
            "remote",
            "add",
            "origin",
            "https://github.com/example/app.git",
        ])
        .unwrap();
        let folder = root.windows_path();
        std::fs::create_dir(folder.join("日本語 sub")).unwrap();
        std::fs::write(folder.join("日本語 sub").join("a.txt"), "a").unwrap();

        // 途中のフォルダを選んでも、リポジトリの一番上になる
        let found = inspect(&repo(1, "Example/App"), &folder.join("日本語 sub")).unwrap();
        assert_eq!(
            check(&found, true),
            LocalStatus::Ready(GitState {
                branch: Some("main".into()),
                changes: 1,
                ahead_behind: None,
            })
        );
        assert_eq!(check(&found, true), check(root, true));
    }

    #[test]
    fn inspects_windows_repo() {
        let dir = TempDir::new("local git");
        assert!(inspect(&repo(1, "example/app"), &dir.0).is_err());
        check_new_repo(&Location::from_path(&dir.0));
    }

    /// WSL の既定のディストリビューションを使う（WSL のある PC でだけ `cargo test -- --ignored` で動かす）
    #[test]
    #[ignore = "WSL が要る"]
    fn inspects_wsl_repo() {
        let sh = |script: &str| run("wsl", &["--exec", "sh", "-c", script]).unwrap();
        let distro = sh("printf %s \"$WSL_DISTRO_NAME\"");
        let path = sh("mktemp -d '/tmp/project bridge.XXXXXX'")
            .trim()
            .to_string();
        assert!(path.starts_with("/tmp/project bridge."));
        let root = Location::Wsl {
            distro,
            path: path.clone(),
        };
        let result = std::panic::catch_unwind(|| check_new_repo(&root));
        run("wsl", &["--exec", "rm", "-rf", "--", &path]).unwrap();
        result.unwrap();
    }
}
