//! アプリがいつ、なぜ終わったかを後から追うための記録。`%APPDATA%\project-bridge\log.txt` に残す。
//!
//! 秘密情報や課題の中身を残さないよう、書くのはアプリ自身の動きだけにする。サービスとのやり取りは書かない。

use std::backtrace::Backtrace;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use crate::store;

/// これを超えていたら、次の起動で `log.old.txt` に移す（前の `log.old.txt` は消える）
const SIZE_LIMIT: u64 = 256 * 1024;
/// 正しく終わったときの、最後の行
const ENDED: &str = "終了";

/// 書く先（始めていないか、場所がわからなければ、何も書かない）
static FILE: OnceLock<PathBuf> = OnceLock::new();

/// 記録を始める。同じファイルに 2 つのアプリが書かないよう、二重起動でないとわかってから呼ぶ
pub fn start(background: bool) {
    let Ok(path) = store::path("log.txt") else {
        return;
    };
    let path = FILE.get_or_init(|| path);
    if let Err(e) = begin(path, background) {
        eprintln!("ログを書けません: {e}");
    }
    record_panics();
}

fn record_panics() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&describe_panic(
            info.location().map(ToString::to_string),
            &Backtrace::force_capture(),
        ));
        default_hook(info);
    }));
}

/// 1 件書く。書けなくても、アプリの動きは止めない
pub fn write(message: &str) {
    if let Some(path) = FILE.get() {
        let _ = append(path, message);
    }
}

/// エラーを書く。開発中に見えるよう、標準エラー出力にも出す
pub fn error(message: &str) {
    eprintln!("{message}");
    write(&format!("エラー: {message}"));
}

/// 正しく終わることを書く（これがないまま次に起動したら、途中で止まったとわかる）
pub fn end() {
    write(ENDED);
}

fn begin(path: &Path, background: bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let ended = match fs::read(path) {
        Ok(bytes) => ended(&String::from_utf8_lossy(&bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        Err(e) => return Err(e),
    };
    if fs::metadata(path).is_ok_and(|file| file.len() > SIZE_LIMIT) {
        fs::rename(path, path.with_extension("old.txt"))?;
    }
    if !ended {
        append(
            path,
            "前回は、終了の記録がないまま止まっている（強制終了か、異常終了）",
        )?;
    }
    let by = if background {
        "Claude Code からの依頼で"
    } else {
        "利用者の操作で"
    };
    append(path, &format!("{by}起動（{}）", env!("CARGO_PKG_VERSION")))
}

/// 最後の行が、正しい終了か
fn ended(text: &str) -> bool {
    text.lines()
        .last()
        .is_none_or(|line| line.ends_with(&format!("] {ENDED}")))
}

fn append(path: &Path, message: &str) -> io::Result<()> {
    let line = format!("{} [{}] {message}\n", now(), std::process::id());
    // 1 回で書き、ほかのスレッドの行と混ざらないようにする
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// panic の文には、処理していた文字列（課題の本文など）が入ることがあるので、場所だけを書く
fn describe_panic(location: Option<String>, backtrace: &Backtrace) -> String {
    let thread = std::thread::current();
    let mut text = format!(
        "内部のエラー（panic）: {}（スレッド: {}）",
        location.as_deref().unwrap_or("場所は不明"),
        thread.name().unwrap_or("名前なし")
    );
    let _ = write!(text, "\n{backtrace}");
    text.trim_end().to_string()
}

/// この PC の時刻（`2026-01-02 03:04:05.678` の形）
fn now() -> String {
    let mut t = SYSTEMTIME::default();
    // SAFETY: t は書き込める有効な領域
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_whether_last_run_ended_and_rotates() {
        let dir = std::env::temp_dir().join(format!("project-bridge-log-{}", std::process::id()));
        let path = dir.join("log.txt");
        let _ = fs::remove_dir_all(&dir);
        let read = || fs::read_to_string(&path).unwrap();

        // 初めての起動では、前回のことは書かない
        begin(&path, false).unwrap();
        assert_eq!(read().lines().count(), 1);
        assert!(read().contains("利用者の操作で起動"));

        // 終了の記録があれば、何も言わない
        append(&path, ENDED).unwrap();
        begin(&path, true).unwrap();
        assert!(!read().contains("前回は"));

        // 終了の記録がないまま、次が始まった
        begin(&path, true).unwrap();
        assert!(read().contains("前回は、終了の記録がないまま止まっている"));

        // 大きくなったら移す。移しても、前回のことはわかる
        append(&path, &"x".repeat(SIZE_LIMIT as usize)).unwrap();
        begin(&path, false).unwrap();
        assert!(dir.join("log.old.txt").is_file());
        assert_eq!(read().lines().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn records_where_it_panicked_but_not_the_text() {
        let path = std::env::temp_dir().join(format!("project-bridge-{}.txt", std::process::id()));
        FILE.set(path.clone()).unwrap();
        record_panics();
        let thread = std::thread::Builder::new().name("試し".into());
        let result = thread.spawn(|| panic!("課題の本文")).unwrap().join();
        assert!(result.is_err());

        let text = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(text.contains("内部のエラー（panic）: src"));
        assert!(text.contains("log.rs:") && text.contains("（スレッド: 試し）"));
        assert!(!text.contains("課題の本文"));
    }
}
