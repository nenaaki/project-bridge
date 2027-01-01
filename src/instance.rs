//! アプリを 1 つだけ動かすための決まりと、中継コマンドからの起動。
//!
//! 名前付きのイベントを使う。Windows が、作ったプロセスの終了と一緒に消すので、後始末は要らない。

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::{Command, Stdio};
use std::ptr::null;

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

/// 中継コマンドがアプリを起動している間だけあるイベント。
/// エクスプローラー越しの起動では引数を渡せないので、これがあればウィンドウを出さずに始める
const BACKGROUND_START: &str = r"Local\project-bridge-background-start";

/// 動いているアプリのイベントの名前。守りたいのは設定のファイルなので、設定の保存先ごとに分ける
/// （保存先を変えて起動した確認用のアプリは、ふだんのアプリと同時に動かせる）
fn running_name(settings: &str) -> String {
    let key = settings.to_lowercase().replace(['\\', '/'], "_");
    format!(r"Local\project-bridge-running-{key}")
}

/// 名前付きのイベントを作るか、あるものを開く。すでにあったかも返す
fn create(name: &str) -> io::Result<(OwnedHandle, bool)> {
    let name = crate::wide(name);
    // SAFETY: name は NUL で終わる UTF-16。自動で戻る、合図のない状態のイベントを作る
    let handle = unsafe { CreateEventW(null(), 0, 0, name.as_ptr()) };
    let error = io::Error::last_os_error();
    if handle.is_null() {
        return Err(error);
    }
    let existed = error.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32);
    // SAFETY: handle は作ったばかりの有効なもので、ほかでは閉じない
    Ok((unsafe { OwnedHandle::from_raw_handle(handle) }, existed))
}

fn exists(name: &str) -> bool {
    let name = crate::wide(name);
    // SAFETY: name は NUL で終わる UTF-16
    let handle = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    // SAFETY: handle は開いたばかりの有効なもので、ここで閉じる
    drop(unsafe { OwnedHandle::from_raw_handle(handle) });
    true
}

/// このアプリが、ただ 1 つ動いているものである印。持っている間、2 つ目は起動しない
pub struct Instance(OwnedHandle);

impl Instance {
    /// 印を取る。同じ設定を使うアプリがすでに動いていれば None。
    /// `show` なら、動いているほうにウィンドウを出すよう合図する
    pub fn claim(show: bool) -> io::Result<Option<Self>> {
        claim(
            &running_name(&std::env::var("APPDATA").unwrap_or_default()),
            show,
        )
    }

    /// 2 つ目が起動されて、ウィンドウを出すよう合図されるのを待つ。待てなければ false
    pub fn wait(&self) -> bool {
        // SAFETY: self が持つ有効なイベント
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), INFINITE) == WAIT_OBJECT_0 }
    }
}

fn claim(name: &str, show: bool) -> io::Result<Option<Instance>> {
    let (event, existed) = match create(name) {
        Ok(result) => result,
        // 管理者として動いているアプリのイベントは開けない。合図はできないが、動いてはいる
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => return Ok(None),
        Err(e) => return Err(e),
    };
    if !existed {
        return Ok(Some(Instance(event)));
    }
    if show {
        // SAFETY: event は有効なイベント。前に出る権利は、利用者が起動したこちらにあるので譲る
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(event.as_raw_handle());
        }
    }
    Ok(None)
}

/// 中継コマンドに起動されたか（ウィンドウを出さずに始める）
pub fn started_in_background() -> bool {
    exists(BACKGROUND_START)
}

/// 起動を頼んだ印。アプリにつながるまで持っておく
pub struct Starting {
    _mark: OwnedHandle,
}

/// 中継コマンドと同じフォルダのアプリを、ウィンドウを出さずに起動する（起動し終わるのは待たない）。
/// `ready` は、アプリがもう待ち受けているか
pub fn start_app(ready: impl FnOnce() -> bool) -> Result<Starting, String> {
    let app = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("project-bridge.exe");
    if !app.is_file() {
        return Err(format!("{} が見つかりません", app.display()));
    }
    let (mark, starting) = create(BACKGROUND_START).map_err(|e| e.to_string())?;
    // 同時に呼ばれたほかの中継コマンドが起動していれば、任せて待つ。重ねて起動すると、印が消えたあとに
    // 始まったものが、利用者の起動と見分けられず、ウィンドウを出してしまう
    if starting || ready() {
        return Ok(Starting { _mark: mark });
    }
    // エクスプローラーに起動させる。直接起動すると、Claude のデスクトップアプリの中では、
    // そのアプリにしか見えない AppData の写しを読んでしまい、終わるときも一緒に終わる
    Command::new("explorer.exe")
        .arg(&app)
        // WSL から呼ばれたときのフォルダ（\\wsl.localhost\...）を引き継がせない
        .current_dir(app.parent().unwrap_or(&app))
        // 標準出力は MCP のやり取りに使っている
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(Starting { _mark: mark })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_one_instance_per_settings_folder() {
        let folder = |name: &str| running_name(&format!(r"C:\test-{}\{name}", std::process::id()));
        let first = claim(&folder("a"), true).unwrap().unwrap();
        // 保存先が違えば、同時に動かせる
        assert!(claim(&folder("b"), true).unwrap().is_some());

        // 大文字小文字が違っても同じ保存先。合図は、動いているほうに届く
        assert!(claim(&folder("A"), true).unwrap().is_none());
        assert!(first.wait());

        // 終われば、また起動できる
        drop(first);
        assert!(claim(&folder("a"), true).unwrap().is_some());
    }

    #[test]
    fn finds_mark_only_while_held() {
        let name = format!(r"Local\project-bridge-test-{}", std::process::id());
        assert!(!exists(&name));
        let (mark, existed) = create(&name).unwrap();
        assert!(!existed && exists(&name));
        drop(mark);
        assert!(!exists(&name));
    }
}
