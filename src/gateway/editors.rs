//! エディタの登録の依頼を受ける。
//!
//! 登録したコマンドは、利用者がボタンを押すとこの PC で動く。AI が読んだ課題の本文などに
//! 紛れた指示で登録されないよう、ここでは利用者に伝えるだけにし、承認はアプリの画面で受ける。

use async_channel::Sender;
use serde::Deserialize;

use crate::launch::{self, Editor};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Registration {
    name: String,
    #[serde(default)]
    windows: String,
    #[serde(default)]
    wsl: String,
}

/// 登録してあるエディタの一覧
pub(super) fn list() -> Result<String, String> {
    let settings = launch::load()?;
    if settings.editors.is_empty() {
        return Ok("登録してあるエディタはありません".into());
    }
    let editors = settings.editors.iter().map(describe);
    Ok(format!(
        "登録してあるエディタ（利用者の承認を待っているものは含まない）\n{}",
        editors.collect::<Vec<_>>().join("\n")
    ))
}

/// 登録を利用者に頼む
pub(super) fn propose(
    registration: Registration,
    proposals: &Sender<Editor>,
) -> Result<String, String> {
    let Registration { name, windows, wsl } = registration;
    let editor = Editor::new(&name, &windows, &wsl)?;
    let settings = launch::load()?;
    let current = settings.find_editor(&editor.name);
    if current == Some(&editor) {
        return Ok(format!("{} は、同じ内容で登録してあります", editor.name));
    }
    let replaces = current.map(|current| format!("\n置き換える前:\n{}", describe(current)));
    let reply = format!(
        "登録を利用者に頼みました。まだ登録されていません。\
        利用者に、project-bridge の画面でコマンドを確かめて承認するよう伝えてください（アプリを終えると、この依頼は消えます）\n{}{}",
        describe(&editor),
        replaces.unwrap_or_default()
    );
    proposals
        .send_blocking(editor)
        .map_err(|_| "登録の依頼を画面に出せませんでした")?;
    Ok(reply)
}

fn describe(editor: &Editor) -> String {
    let commands = editor.commands().map(|(label, command)| {
        let missing = if launch::is_installed(command) {
            ""
        } else {
            "（この PC に、プログラムが見つからない）"
        };
        format!("\n  {label}: {command}{missing}")
    });
    format!("- {}{}", editor.name, commands.collect::<String>())
}
