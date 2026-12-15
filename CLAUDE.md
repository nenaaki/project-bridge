# project-bridge

## プロジェクト概要

Windows 用のデスクトップアプリ（Rust）。アプリの目的は `<未設定>`（決まったらここに書く。推測で埋めない）。

いまある機能（詳しくは README.md）:

- タスクトレイに常駐する（ウィンドウを閉じてもトレイに残り、トレイの「終了」で終える）
- Claude のサブスク（API ではなく claude.ai のアカウント）を使えるかを、Claude Code の CLI で確かめる
- GitHub のログイン状態を gh CLI で確かめ、アクセスできるリポジトリの一覧を出す
- Backlog のスペース（複数）に API キーで接続し、キーを Windows の資格情報マネージャーに保存する
- GitHub のリポジトリと Backlog のプロジェクトを関連付ける（いまは 1:1。あとで多対多にする見込みなので、データは組の並びで持ち、`links::CARDINALITY` で切り替える）
- 認証で WebView は使わない。ブラウザが要るときは標準ブラウザを開く

## GUI

- Zed から切り出された GUI ライブラリ **GPUI** を使う（crates.io の `gpui`。2026-12-15 時点で 0.3.0、Apache-2.0）
  - リポジトリ: https://github.com/zed-industries/gpui ／ ドキュメント: https://docs.rs/gpui ／ サイト: https://gpui.rs
- 対象は Windows だけ。Linux 向けの既定の feature（`wayland`・`x11`）は要らないので、入れるときは `default-features = false` にして必要な feature（`font-kit`・`windows-manifest` など）だけ選ぶ
- GPUI は版ごとに API が変わりやすい。書く前に、使っている版の docs.rs かリポジトリの examples で API を確かめる（記憶で書かない）。ソースは `~/.cargo/registry/src/*/gpui-0.3.0/` にある
- 部品集（ボタン・入力欄など）が要るときの候補は `gpui-component`。入れるかは利用者と決める（いまは入れていない。入力欄は `main.rs` の簡易版で、英数字・Backspace・Ctrl+V だけ）
- GPUI は Windows では既定で「最後のウィンドウを閉じたら終了」する。トレイ常駐のため、トレイを出せたときは `QuitMode::Explicit` にしている

## 環境

- Rust **1.100**（edition 2024）。`rust-toolchain.toml` で固定している。gpui 0.3.0 が Rust 1.97 では未安定の機能を使うため
- ターゲットは `x86_64-pc-windows-gnu`。リンクと `windres`（gpui のマニフェスト埋め込み）に WinLibs（MinGW-w64）を使う
- ビルドには Windows SDK（10.0.26100）の `fxc.exe` が要る（gpui の描画部分がシェーダーをコンパイルするため）。ないと `Failed to find the Windows SDK` で止まる
- 実行時に `claude`（Claude Code）と `gh`（GitHub CLI）を呼ぶ
- Windows 11。シェルは PowerShell が主、Bash（Git Bash）も使える
- `cargo` を複数同時に起動すると、rustup のツールチェーンのインストールがぶつかって壊れることがある。壊れたら README の「困ったとき」の手順で入れ直す

## フォルダ構成

```
src/
  main.rs          # 入口。画面（GPUI のビュー）、ウィンドウの開閉、トレイとのつなぎ込み
  tray.rs          # タスクトレイのアイコンとメニュー
  claude_auth.rs   # Claude のサブスクの確認（claude auth status）
  github_auth.rs   # GitHub のログイン状態・ブラウザログイン・リポジトリ一覧（gh）
  backlog.rs       # Backlog の API キーの確認と保存（複数スペース）・プロジェクト一覧
  links.rs         # リポジトリ ↔ Backlog プロジェクトの関連付け（%APPDATA%\project-bridge\links.json）
  cli.rs           # 外部コマンドを、コンソール窓を出さずに呼ぶ共通処理
target/            # ビルド成果物（Git 管理外）
```

## 実装の決まりごと

- 外部コマンドは `cli.rs` の `cli::run` / `cli::command` で呼ぶ（コンソール窓を出さない。`claude.cmd` のようなバッチファイルは `cmd /C` で呼ぶ）
- CLI の呼び出しや通信など時間のかかる処理は、UI スレッドで行わない。`MainView::run_in_background` で裏のスレッドに回す
- 資格情報マネージャーを使うテストは、サービス名が `project-bridge-test` になる（`#[cfg(test)]`）。アプリ本来の登録（`project-bridge`）には触れない
- 秘密情報でない設定（関連付けなど）は `%APPDATA%\project-bridge\` に JSON で保存する。テストは一時フォルダに書き、`links::load` / `links::save`（本物の保存先）は使わない
- 関連付けはリポジトリ・プロジェクトとも ID で持つ（名前は表示用の控え）。保存形式を変えるときは `links.rs` の `FILE_VERSION` を上げる

## よく使うコマンド

```powershell
cargo build          # ビルド
cargo run            # 実行
cargo test           # テスト
cargo fmt            # 整形
cargo clippy         # lint
```

## 約束

- 回答・コメント・コミットメッセージは日本語で書く
- 変更したら `cargo fmt` と `cargo clippy` を通し、`cargo test` が通ることを確かめてから報告する
- 依存クレートを足すときは、何のために入れるかを利用者に伝える
- コミット・push は利用者に頼まれたときだけ行う

## 秘密情報の禁止事項

このリポジトリは GitHub で公開されている。API キー・トークンなどの秘密情報を、リポジトリに入れない。

- 本物の API キー・トークン・パスワードを、コード・テスト・README・コメント・コミットメッセージに書かない。テストでは `KEY-A` のような作り物の値だけを使う
- 秘密情報をプロジェクトのフォルダにファイルとして保存しない（メモ・ログ・設定ファイル・`.env` なども含む）。アプリが保存するのは Windows の資格情報マネージャーだけにする
- 実在する組織名・スペース名・ユーザー名・メールアドレスなど、利用者の環境を特定できる情報も書かない。例には `example.backlog.jp` のような架空の値を使う
- ログ・エラーメッセージ・画面に秘密情報を出さない（URL に入る場合は伏せる）
- コミットする前に `git diff --staged` で差分を見て、上のものが入っていないことを確かめる。入っていたらコミットせず、利用者に伝える
