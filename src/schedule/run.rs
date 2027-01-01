//! 作業場所で Claude Code を、窓を出さずに 1 回だけ実行する。
//!
//! できることは、その作業場所の Claude Code の設定に従う。答える人がいないので、確認が要る操作は断らせる。
//! プロンプトは標準入力で渡す（コマンドの一部にすると、記号が別の意味に読まれる）。

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};

use super::{Outcome, Plan};
use crate::cli::{self, CliError};
use crate::launch;
use crate::local::{self, Location};

/// これより長くかかったら止める（1 つずつ実行するので、終わらないものがあると、ほかが動けない）
const TIMEOUT: Duration = Duration::from_secs(60 * 60);

const CLAUDE_ARGS: [&str; 5] = [
    "-p",
    "--output-format",
    "json",
    "--permission-prompts",
    "none",
];

/// WSL の中で動かすもの。claude の探し方は `claude::clients` と同じ
const WSL_SCRIPT: &str = r#"s=${SHELL:-/bin/sh}
p=$("$s" -lic 'command -v claude' 2>/dev/null </dev/null | tail -n 1)
case "$p" in ''|/mnt/*) exit 127;; esac
exec "$s" -lic 'claude -p --output-format json --permission-prompts none'"#;

/// 実行の結果
pub struct Finished {
    pub outcome: Outcome,
    pub text: String,
    pub session: Option<String>,
}

impl Finished {
    pub fn failed(text: impl Into<String>) -> Self {
        Self::without_answer(Outcome::Failed, text)
    }

    fn without_answer(outcome: Outcome, text: impl Into<String>) -> Self {
        Self {
            outcome,
            text: text.into(),
            session: None,
        }
    }
}

/// 実行しているものを、そこから始まったものも含めて止める。
/// これを持つアプリが終わると（異常終了でも）、Windows が一緒に止める。
/// 結果を残せないまま、見えないところで動き続けないようにするため
#[derive(Clone)]
pub struct Stopper {
    job: Arc<OwnedHandle>,
    /// 止めた理由
    reason: Arc<Mutex<Option<&'static str>>>,
}

impl Stopper {
    pub fn new() -> io::Result<Self> {
        // SAFETY: 引数はどちらも省ける。返ったハンドルは、ここだけが持つ
        let job = unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(job)
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: limits は、渡した大きさの有効な領域
        let set = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            job: Arc::new(job),
            reason: Arc::default(),
        })
    }

    pub fn stop(&self, reason: &'static str) {
        let mut stopped = self.reason.lock().unwrap_or_else(PoisonError::into_inner);
        stopped.get_or_insert(reason);
        self.end();
    }

    fn reason(&self) -> Option<&'static str> {
        *self.reason.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self) {
        // SAFETY: job は有効なハンドル
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }

    fn hold(&self, child: &Child) -> io::Result<()> {
        // SAFETY: どちらも有効なハンドル
        let held =
            unsafe { AssignProcessToJobObject(self.job.as_raw_handle(), child.as_raw_handle()) };
        if held == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

/// 実行して、終わるまで待つ（UI スレッドでは呼ばない）
pub fn run(plan: &Plan, stopper: &Stopper) -> Finished {
    if !plan.start_wsl && local::wsl_stopped(&plan.location) {
        return Finished::without_answer(
            Outcome::Skipped,
            "WSL が止まっていたので、実行しませんでした。予定を変えて「止まっている WSL を起動する」を選ぶと、起動して実行します",
        );
    }
    let command = match command(&plan.location) {
        Ok(command) => command,
        Err(e) => return Finished::failed(e),
    };
    let output = match output(command, &plan.prompt, stopper, TIMEOUT) {
        Ok(output) => output,
        Err(e) => return Finished::failed(e),
    };
    if let Some(reason) = stopper.reason() {
        return Finished::without_answer(Outcome::Stopped, reason);
    }
    // 9009 は cmd の、127 は WSL_SCRIPT の「見つからない」
    if matches!(output.code, Some(127 | 9009)) {
        return Finished::failed("この作業場所では、Claude Code が見つかりません");
    }
    read_answer(&output.stdout).unwrap_or_else(|| {
        let text = [&output.stderr, &output.stdout]
            .into_iter()
            .map(|text| text.trim())
            .find(|text| !text.is_empty());
        Finished::failed(format!(
            "Claude Code の答えを読めませんでした: {}",
            text.unwrap_or("理由は不明です")
        ))
    })
}

fn command(location: &Location) -> Result<Command, String> {
    Ok(match location {
        Location::Windows { path } => {
            let path = launch::claude_folder(path)?;
            let mut command = cli::command("claude", &CLAUDE_ARGS);
            command.current_dir(path);
            command
        }
        Location::Wsl { distro, path } => {
            let args = ["-d", distro, "--cd", path, "--exec", "sh", "-c", WSL_SCRIPT];
            let mut command = cli::command("wsl", &args);
            // wsl.exe 自身のメッセージは、指定しないと UTF-16 で出る
            command.env("WSL_UTF8", "1");
            command
        }
    })
}

struct Output {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn output(
    mut command: Command,
    input: &str,
    stopper: &Stopper,
    timeout: Duration,
) -> Result<Output, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| CliError::Spawn(e).message("Claude Code"))?;
    if let Err(e) = stopper.hold(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("Claude Code を実行できません（{e}）"));
    }
    // 始める前に「止める」が押されていたら、いま止める
    if stopper.reason().is_some() {
        stopper.end();
    }
    let (mut stdin, stdout, stderr) = (
        child.stdin.take(),
        read_all(child.stdout.take()),
        read_all(child.stderr.take()),
    );
    let input = input.to_string();
    thread::spawn(move || {
        stdin
            .as_mut()
            .map(|stdin| stdin.write_all(input.as_bytes()))
    });

    let (ended, waiting) = mpsc::channel::<()>();
    let timer = stopper.clone();
    let timer = thread::spawn(move || {
        if waiting.recv_timeout(timeout) == Err(mpsc::RecvTimeoutError::Timeout) {
            timer.stop("時間がかかりすぎたので、止めました（上限は 1 時間）");
        }
    });
    let status = child.wait();
    drop(ended);
    let _ = timer.join();
    // 残ったものが出力をつかんだままだと読み終わらないので、ここで一緒に終わらせる
    stopper.end();
    let text = |reader: thread::JoinHandle<Vec<u8>>| {
        String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned()
    };
    Ok(Output {
        code: status.map_err(|e| e.to_string())?.code(),
        stdout: text(stdout),
        stderr: text(stderr),
    })
}

fn read_all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    })
}

/// `claude -p --output-format json` の答えのうち、使う項目だけ
#[derive(Deserialize)]
struct Answer {
    is_error: bool,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    subtype: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    permission_denials: Vec<Denial>,
}

#[derive(Deserialize)]
struct Denial {
    tool_name: String,
}

/// 答えを読む。シェルの設定が何か出すことがあるので、後ろの行から探す
fn read_answer(stdout: &str) -> Option<Finished> {
    let answer: Answer = stdout
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line.trim()).ok())?;
    let mut text = answer.result.unwrap_or_default().trim().to_string();
    if text.is_empty() {
        text = match answer.subtype.filter(|_| answer.is_error) {
            Some(kind) => format!("答えがないまま終わりました（{kind}）"),
            None => "（答えは空でした）".into(),
        };
    }
    let mut denied: BTreeMap<&str, usize> = BTreeMap::new();
    for denial in &answer.permission_denials {
        *denied.entry(&denial.tool_name).or_default() += 1;
    }
    if !denied.is_empty() {
        let denied: Vec<String> = denied
            .iter()
            .map(|(tool, count)| format!("{tool}（{count} 回）"))
            .collect();
        text.push_str(&format!(
            "\n\n許可されていないので断った操作: {}",
            denied.join("、")
        ));
    }
    Some(Finished {
        outcome: if answer.is_error {
            Outcome::Failed
        } else {
            Outcome::Done
        },
        text,
        session: answer.session_id,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn reads_answers() {
        let done = read_answer(
            "ようこそ\n{\"type\":\"result\",\"is_error\":false,\"result\":\"2\\n\",\"session_id\":\"s\",\"permission_denials\":[{\"tool_name\":\"Write\"},{\"tool_name\":\"Bash\"},{\"tool_name\":\"Write\"}]}\n",
        )
        .unwrap();
        assert_eq!(done.outcome, Outcome::Done);
        assert_eq!(
            done.text,
            "2\n\n許可されていないので断った操作: Bash（1 回）、Write（2 回）"
        );
        assert_eq!(done.session.as_deref(), Some("s"));
        let failed = read_answer(r#"{"is_error":true,"subtype":"error_max_turns"}"#).unwrap();
        assert_eq!(failed.outcome, Outcome::Failed);
        assert!(failed.text.contains("error_max_turns"));
        assert!(read_answer("command failed").is_none());
    }

    #[test]
    fn passes_the_prompt_and_reads_the_output() {
        let stopper = Stopper::new().unwrap();
        // 受け口より長くても詰まらない
        let input = "課題 & \"引用\" %PATH%\r\n".repeat(5000);
        let command = cli::command("findstr", &["^"]);
        let output = output(command, &input, &stopper, TIMEOUT).unwrap();
        assert_eq!(output.stdout, input);
        assert_eq!(output.code, Some(0));
    }

    #[test]
    fn stops_everything_it_started() {
        let start = Instant::now();
        let slow = || cli::command("cmd", &["/C", "ping -n 30 127.0.0.1 & echo end"]);
        let timed_out = Stopper::new().unwrap();
        let text = output(slow(), "", &timed_out, Duration::from_millis(300)).unwrap();
        assert!(timed_out.reason().unwrap().contains("時間"));
        assert!(!text.stdout.contains("end"));
        // 始まる前に止められても、残らない
        let early = Stopper::new().unwrap();
        early.stop("利用者");
        output(slow(), "", &early, TIMEOUT).unwrap();
        assert_eq!(early.reason(), Some("利用者"));
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    #[ignore = "WSL が要る"]
    fn stops_what_runs_in_wsl() {
        let mark = format!("{}", 7000 + std::process::id() % 1000);
        let script = format!("sleep {mark}; echo end");
        let stopper = Stopper::new().unwrap();
        let command = cli::command("wsl", &["--exec", "sh", "-c", &script]);
        output(command, "", &stopper, Duration::from_secs(2)).unwrap();
        thread::sleep(Duration::from_secs(1));
        let find = ["--exec", "pgrep", "-fx", &format!("sleep {mark}")];
        let left = cli::run("wsl", &find).unwrap();
        assert!(!left.status.success(), "WSL の中に残っている");
    }
}
