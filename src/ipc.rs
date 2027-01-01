//! 中継コマンドと常駐アプリのやり取り。Windows の名前付きパイプを使い、ポートは開かない。
//!
//! 1 回の接続で、依頼と応答を 1 行の JSON で 1 つずつやり取りする。
//! パイプにつなげるのは、アプリを動かしている本人（と SYSTEM）だけ。ほかの PC からの接続は拒む。

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use crate::wide;
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
};

/// やり取りの形の版（変えたら上げる。パイプの名前に入るので、版の違う相手とはつながらない）
const VERSION: u32 = 1;
/// 1 つの依頼・応答の大きさの上限
const MESSAGE_LIMIT: u64 = 4 * 1024 * 1024;
/// 起動したアプリにつながるまで待つ時間の上限
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// ツールの実行の依頼
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub tool: String,
    pub arguments: serde_json::Value,
    /// Claude Code を開いているフォルダ
    pub folder: String,
}

/// ツールの実行の結果（Err はツールのエラーとして Claude に伝える文）
pub type Response = Result<String, String>;

/// 利用者ごとのパイプの名前
pub fn pipe_name() -> String {
    let user = |key| std::env::var(key).unwrap_or_default();
    // パイプの名前に \ は使えない
    let user = format!("{}-{}", user("USERDOMAIN"), user("USERNAME")).replace('\\', "_");
    format!(r"\\.\pipe\project-bridge-v{VERSION}-{user}")
}

/// パイプの口を 1 つ作る
fn create(name: &[u16], first: bool) -> io::Result<File> {
    // 所有者（OW）と SYSTEM（SY）だけに許す
    let sddl = wide("D:P(A;;GA;;;OW)(A;;GA;;;SY)");
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: sddl は NUL で終わる UTF-16。descriptor に入った領域は下で LocalFree する
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // 最初の 1 つは、同じ名前のパイプがすでにあれば失敗させる（ほかのプログラムの口に混ざらないように）
    let first = if first {
        FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        0
    };
    // SAFETY: name は NUL で終わる UTF-16。attributes は呼び出しの間生きている
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            1 << 16,
            1 << 16,
            0,
            &attributes,
        )
    };
    let error = io::Error::last_os_error();
    // SAFETY: descriptor は上の変換で確保されたもの
    unsafe { LocalFree(descriptor) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(error);
    }
    // SAFETY: handle は作ったばかりの有効なもので、ほかでは閉じない
    Ok(unsafe { File::from_raw_handle(handle) })
}

/// 常駐アプリ側の待ち受け
pub struct Listener {
    name: Vec<u16>,
    /// 次の接続を待つ口（作れなかったときは None）
    pending: Option<File>,
}

impl Listener {
    /// 待ち受けを始める。同じ名前で待っているアプリがあれば失敗する
    pub fn bind(name: &str) -> io::Result<Self> {
        let name = wide(name);
        let pending = Some(create(&name, true)?);
        Ok(Self { name, pending })
    }

    /// 接続を 1 つ受ける
    fn accept(&mut self) -> io::Result<File> {
        let pipe = match self.pending.take() {
            Some(pipe) => pipe,
            None => create(&self.name, false)?,
        };
        // SAFETY: pipe は有効なパイプの口。同期で待つので OVERLAPPED は要らない
        if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) {
                return Err(error);
            }
        }
        // 接続が重なっても受けられるよう、次の口を先に作っておく
        self.pending = create(&self.name, false).ok();
        Ok(pipe)
    }

    /// 接続を受け続け、1 つずつ別のスレッドで `handler` に渡す
    pub fn run(mut self, handler: impl Fn(Request) -> Response + Clone + Send + 'static) {
        loop {
            match self.accept() {
                Ok(pipe) => {
                    let handler = handler.clone();
                    std::thread::spawn(move || {
                        // 相手が先に切ったときなどは、返す先がないので何もしない
                        let _ = answer(pipe, handler);
                    });
                }
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    }
}

fn answer(mut pipe: File, handler: impl Fn(Request) -> Response) -> io::Result<()> {
    let request = read_message(&pipe)?;
    write_message(&mut pipe, &handler(request))?;
    // 相手が読み終える前に閉じると応答が消えるので、読み終えるまで待つ
    pipe.sync_all()
}

fn read_message<T: for<'a> Deserialize<'a>>(pipe: &File) -> io::Result<T> {
    let mut line = String::new();
    BufReader::new(pipe.take(MESSAGE_LIMIT)).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

fn write_message(pipe: &mut File, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    pipe.write_all(&line)
}

/// 中継コマンド側: 常駐アプリに実行を頼み、結果を待つ。
/// 動いていなければ `start` で起動し、つながるまで待つ。`start` の戻り値は、それまで持っておく
pub fn call<T>(
    name: &str,
    request: &Request,
    start: impl FnOnce() -> Result<T, String>,
) -> Response {
    let mut pipe = match connect(name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let _starting = start().map_err(|e| {
                format!("project-bridge が動いておらず、起動もできません（{e}）。利用者に、project-bridge を起動するよう伝えてください")
            })?;
            connect_started(name).map_err(|e| {
                format!("project-bridge を起動しましたが、つながりません（{e}）。利用者に、project-bridge の画面を確かめるよう伝えてください")
            })
        }
        result => result.map_err(|e| format!("project-bridge につながりません（{e}）")),
    }?;
    write_message(&mut pipe, request)
        .and_then(|()| read_message::<Response>(&pipe))
        .unwrap_or_else(|e| Err(format!("project-bridge から応答がありません（{e}）")))
}

/// 常駐アプリが待ち受けているか（つながずに確かめる）
pub fn is_listening(name: &str) -> bool {
    let name = wide(name);
    // SAFETY: name は NUL で終わる UTF-16。待つのは 1 ミリ秒だけ
    let free = unsafe { WaitNamedPipeW(name.as_ptr(), 1) } != 0;
    free || io::Error::last_os_error().raw_os_error() != Some(ERROR_FILE_NOT_FOUND as i32)
}

/// 起動し始めたアプリが待ち受けるのを待って、つなぐ
fn connect_started(name: &str) -> io::Result<File> {
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        match connect(name) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

fn connect(name: &str) -> io::Result<File> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let result = OpenOptions::new()
            .read(true)
            .write(true)
            // つないだ先に、こちらの権限で動くことを許さない
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name);
        match result {
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_over_pipe() {
        let name = format!(r"\\.\pipe\project-bridge-test-{}-calls", std::process::id());
        let request = |tool: &str| Request {
            tool: tool.into(),
            arguments: serde_json::json!({"語": "値\n2 行目"}),
            folder: r"C:\作業 1".into(),
        };
        let failed = call(&name, &request("a"), || Err::<(), _>("ない".into())).unwrap_err();
        assert!(failed.contains("起動もできません（ない）"));
        assert!(!is_listening(&name));

        // 動いていなければ起動し、遅れて待ち受けを始めても、つながるまで待つ
        let start = || {
            let name = name.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                Listener::bind(&name).unwrap().run(|r| {
                    if r.tool == "bad" {
                        Err("だめ".into())
                    } else {
                        Ok(format!("{}:{}:{}", r.tool, r.arguments["語"], r.folder))
                    }
                })
            });
            Ok(())
        };
        assert!(call(&name, &request("a"), start).is_ok());

        // 動いていれば、起動しない
        assert!(is_listening(&name));
        let running =
            || -> Result<(), String> { panic!("動いているのに起動しようとした") };
        // 2 つ目のアプリは待ち受けられない
        assert!(Listener::bind(&name).is_err());
        assert_eq!(call(&name, &request("bad"), running), Err("だめ".into()));

        // 同時に呼んでも、それぞれの答えが返る
        let threads: Vec<_> = (0..16)
            .map(|i| {
                let (name, request) = (name.clone(), request(&format!("t{i}")));
                std::thread::spawn(move || (i, call(&name, &request, running)))
            })
            .collect();
        for thread in threads {
            let (i, response) = thread.join().unwrap();
            assert_eq!(response, Ok(format!("t{i}:\"値\\n2 行目\":C:\\作業 1")));
        }
    }
}
