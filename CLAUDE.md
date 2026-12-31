# project-bridge

## プロジェクト概要

Windows 用のデスクトップアプリ（Rust）。アプリの目的は、案件ごとにまとめた GitHub・Backlog・ローカルリポジトリ・共有フォルダをもとに、Claude Code へ必要な情報とツールを渡す **MCP ゲートウェイ**。

方針:

- 高度な機能は持たせない。AI がプロジェクトの状態を判断するための**事実を渡す**ところまでにし、評価や判定はしない
- 要件・仕様・設計・テストの理解は、GitHub のリポジトリの中のナレッジベースで行う。タスク・問答・自動で処理すべきことは、タスク管理（Backlog か GitHub の Issue）に集める
- ナレッジは読むだけ。機械的に作ったり直したりしない。共有フォルダは場所と有無だけを扱い、中の原本は読み書きしない
- **GitHub のルール・ブランチ保護・リポジトリの設定は、絶対に書き換えない**（利用者の指示）。書き換える処理やツールを作らず、開発の作業中に gh などで変えることもしない。GitHub への問い合わせは `github_api.rs` を通し、GET と GraphQL の query だけにする
- 原本と接続しているかは、プロジェクト自体の状態として扱う（ナレッジの `index.md` の `x-project-sources`）。切り離し済みなら、原本が見つからなくてもエラーにしない

実装済み: 土台、Backlog の課題の読み取り、プロジェクトの状態、案件のまとまりとつながりの図。後回し: Backlog への書き込み（アプリ側で確認してから）。保留: okfast（OKF 文書の検索）の組み込み

いまある機能（詳しくは README.md）:

- タスクトレイに常駐する（ウィンドウを閉じてもトレイに残り、トレイの「終了」で終える）
- Claude のサブスク（API ではなく claude.ai のアカウント）を使えるかを、Claude Code の CLI で確かめる
- GitHub のログイン状態を gh CLI で確かめ、アクセスできるリポジトリの一覧を出す
- Backlog のスペース（複数）に OAuth 2.0 か API キーで接続し、認証情報を Windows の資格情報マネージャーに保存する（API キーは使えなくなる見込みのため OAuth を加えた）
- 案件に名前を付け、Backlog のプロジェクト・GitHub のリポジトリ・共有フォルダをいくつでも入れ、つながりを図で示す。箱から箱へドラッグして線を引き（Backlog ↔ リポジトリ、共有フォルダ ↔ リポジトリ）、箱はアプリが並べる。線は対応を示すだけで、読める課題の範囲は変えない。1 つのリポジトリは 1 つの案件にだけ入る（フォルダから案件を 1 つに決めるため）
- Backlog のプロジェクトに、案件ごとの使い方（用途・閲覧範囲（自社・協力会社・顧客）・AI の書き込みの可否・メモ）を付け、MCP の返事に添える。読める課題の範囲は変えない。「未設定」を「自社だけ」や「可」と扱わない。書き込みのツールを作るときは、「可」のプロジェクトだけを対象にする
- リポジトリごとに、作業報告のもとにするもの（案件の Backlog のどれか、またはそのリポジトリの GitHub の Issue）を 1 つ決め、MCP の返事に添える（`Case::reports`。Backlog は線のあるものに限り、線を外すと設定も消える）。Issue は `github_issues` / `github_issue` で読む（タスク管理に入れたリポジトリだけ。書き込みはない）
- 図の左の列は「タスク管理」で、Backlog のプロジェクトか、案件のリポジトリの GitHub の Issue を入れる（`Case::issues`）。作業報告のもとを Issue にしたものは必ずここに入り、外すと設定も消える。公開リポジトリの Issue は誰でも読めることを画面と MCP の返事に出す
- リポジトリに、この PC の作業場所（ローカルリポジトリ。Windows・WSL。1 つのリポジトリに複数可）を登録し、ブランチや未コミットの変更を出す。git は読み取りだけに使う
- Claude Code から MCP のツール（いまのプロジェクト・プロジェクトの状態・Backlog の課題と GitHub の Issue の一覧・詳細）を使えるようにする。いまは読み取りだけ
- リポジトリごとに、GitHub のブランチと PR のルール（既定のマージ先・PR が必須か・必須のチェック・マージの方法など）を読み、案件の画面に折りたたんで出し、`project_status` でも返す
- リポジトリごとに、ブランチと PR の運用（PR を使うか・マージ先・マージの方法）を、GitHub のルールが許す範囲から選べる（`workflow.rs`・`Case::workflows`）。既定は PR とマージコミット。ルールに合わなくなっても勝手に変えず、合わないことを伝える
- Windows と WSL のディストリビューションごとに、Claude Code から使えるか（登録とつながり）を「接続の設定」と、作業場所の箱のバッジに出す（`claude_clients.rs`）。登録は変えない
- 認証で WebView は使わない。ブラウザが要るときは標準ブラウザを開く

## GUI

- Zed から切り出された GUI ライブラリ **GPUI** を使う（crates.io の `gpui`。2026-12-15 時点で 0.3.0、Apache-2.0）
  - リポジトリ: https://github.com/zed-industries/gpui ／ ドキュメント: https://docs.rs/gpui ／ サイト: https://gpui.rs
- 対象は Windows だけ。Linux 向けの既定の feature（`wayland`・`x11`）は要らないので、入れるときは `default-features = false` にして必要な feature（`font-kit`・`windows-manifest` など）だけ選ぶ
- GPUI は版ごとに API が変わりやすい。書く前に、使っている版の docs.rs かリポジトリの examples で API を確かめる（記憶で書かない）。ソースは `~/.cargo/registry/src/*/gpui-0.3.0/` にある
- 部品集（ボタン・入力欄など）が要るときの候補は `gpui-component`。入れるかは利用者と決める（いまは入れていない。日本語を打つ入力欄は `text_input.rs`。接続の設定の入力欄は `main.rs` の簡易版で、英数字・Backspace・Ctrl+V だけ）
- 細い箱の片側だけの `border_dashed` は描かれない。線は `canvas` と `PathBuilder` で描く（`case_view.rs` の `paint_curve`）
- `can_drop` が false の要素に落とすと、ドラッグしていたものは消え、外側の要素にも届かない。`can_drop` は使わず、どの要素も受け取って、中で何をするかを決める（`case_drag.rs`）
- GPUI は Windows では既定で「最後のウィンドウを閉じたら終了」する。トレイ常駐のため、トレイを出せたときは `QuitMode::Explicit` にしている

## 環境

- Rust **1.100**（edition 2024）。`rust-toolchain.toml` で固定している。gpui 0.3.0 が Rust 1.97 では未安定の機能を使うため
- ターゲットは `x86_64-pc-windows-gnu`。リンクと `windres`（gpui のマニフェスト埋め込み）に WinLibs（MinGW-w64）を使う
- ビルドには Windows SDK（10.0.26100）の `fxc.exe` が要る（gpui の描画部分がシェーダーをコンパイルするため）。ないと `Failed to find the Windows SDK` で止まる
- 実行時に `claude`（Claude Code）・`gh`（GitHub CLI）・`git`・`wsl`（WSL のリポジトリがあるときだけ）を呼ぶ
- Windows 11。シェルは PowerShell が主、Bash（Git Bash）も使える
- `cargo` を複数同時に起動すると、rustup のツールチェーンのインストールがぶつかって壊れることがある。壊れたら README の「困ったとき」の手順で入れ直す

## フォルダ構成

```
src/
  lib.rs           # アプリと中継コマンドの共通部分（ipc・mcp）
  ipc.rs           # アプリと中継コマンドのやり取り（名前付きパイプ）
  mcp.rs           # MCP のやり取り（標準入出力）とツールの一覧
  bin/project-bridge-mcp.rs  # 中継コマンド（Claude Code が起動する）
  gateway.rs       # ツールの依頼を受けて実行する。いまの案件を決める
  backlog_issues.rs # Backlog の課題を読んで文章にする
  knowledge.rs     # リポジトリのナレッジ（OKF）の事実を集める（git grep で数えるだけ）
  github_api.rs    # GitHub への問い合わせ（gh）。GET と GraphQL の query だけ
  github_issues.rs # GitHub の Issue を読んで文章にする（読み取り専用）
  github_rules.rs  # GitHub のブランチと PR のルールを読む（読み取り専用）
  main.rs          # 入口。画面（GPUI のビュー）、ウィンドウの開閉、トレイとのつなぎ込み
  tray.rs          # タスクトレイのアイコンとメニュー
  claude_clients.rs # Windows と WSL ごとの Claude Code から使えるかの確認（claude mcp get）
  claude_auth.rs   # Claude のサブスクの確認（claude auth status）
  github_auth.rs   # GitHub のログイン状態・ブラウザログイン・リポジトリ一覧（gh）
  backlog.rs       # Backlog の接続の確認と認証情報の保存（複数スペース）・プロジェクト一覧
  backlog_oauth.rs # Backlog の OAuth 2.0 のログイン（許可の受け取り・トークンの発行と更新）
  cases.rs         # 案件（%APPDATA%\project-bridge\cases.json）と、前の版の links.json からの移行
  project_usage.rs # Backlog のプロジェクトの使い方（用途・閲覧範囲（自社・協力会社・顧客）・AI の書き込みの可否・メモ）
  workflow.rs      # ブランチと PR の運用。GitHub のルールが許す範囲と合わせる
  case_view.rs     # 案件の画面（つながりの図、足すものを選ぶ欄）
  case_drag.rs     # 図で、箱をつかんでつなぐ・入れる・移す操作。落としたフォルダの見分け
  case_map.rs      # つながりの図の、箱の並べ方・線の形・動きの計算
  text_input.rs    # 日本語（IME）を打てる 1 行の入力欄
  local_repos.rs   # ローカルリポジトリ（Windows・WSL）の関連付けと状態（%APPDATA%\project-bridge\local_repos.json）
  scroll.rs        # ホイールで、画面全体と中の一覧のどちらを動かすかを決める
  store.rs         # 設定ファイル（%APPDATA%\project-bridge）の読み書きの共通処理
  cli.rs           # 外部コマンドを、コンソール窓を出さずに呼ぶ共通処理
scripts/update.ps1 # ふだん使う版を %USERPROFILE%\.project-bridge に置き、起動し直す
knowledge/         # このプロジェクトのナレッジ（OKF 0.3）。目的・決めたことと理由・実装の仕組み。入口は index.md
target/            # ビルド成果物（Git 管理外）
```

## 実装の決まりごと

- 外部コマンドは `cli.rs` の `cli::run` / `cli::command` で呼ぶ（コンソール窓を出さない。`claude.cmd` のようなバッチファイルは `cmd /C` で呼ぶ）
- CLI の呼び出しや通信など時間のかかる処理は、UI スレッドで行わない。`MainView::run_in_background` で裏のスレッドに回す
- 資格情報マネージャーを使うテストは、サービス名が `project-bridge-test` になる（`#[cfg(test)]`）。アプリ本来の登録（`project-bridge`）には触れない
- 秘密情報でない設定（関連付けなど）は `%APPDATA%\project-bridge\` に JSON で保存する。テストは一時フォルダに書き、`cases::load` / `cases::load_or_migrate` / `cases::save`・`local_repos::load` / `local_repos::save`（本物の保存先）は使わない
- MCP のためにポートを開かない。中継コマンドは MCP のやり取りだけを受け持ち、認証情報やツールの中身は持たせない（`gateway.rs` に置く）
- ツールを足すときは `mcp.rs` の `tools` と `gateway.rs` の `handle` の両方に書く。いまの案件に入っているもの以外には触れさせない
- パイプのやり取りの形を変えたら `ipc.rs` の `VERSION` を上げる
- WSL のリポジトリには WSL の中の git を使う（`local_repos::Location`）。止まっている WSL を、利用者の操作なしに起動しない
- WSL が要るテストは `#[ignore]` にする。`local_repos.rs` を変えたら `cargo test -- --include-ignored` で動かす
- 案件のリポジトリ・プロジェクトは ID で持つ（名前は表示用の控え）。保存形式を変えるときは `cases.rs` の `FILE_VERSION` を上げる
- 設定のファイルを読めなかったときは、上書きしないよう変更を断る（`refuse_when_broken`）
- 画面を確かめるときは、`APPDATA` を設定のコピーに向けて起動し、本物の設定を変えない（`GH_CONFIG_DIR` は本物の `%APPDATA%\GitHub CLI` に向ける）

## よく使うコマンド

```powershell
cargo build          # ビルド
cargo run            # 実行
cargo test           # テスト
cargo fmt            # 整形
cargo clippy         # lint
.\scripts\update.ps1 # ふだん使う版（Claude Code に登録してあるもの）を最新にする
```

## 約束

- 回答・コメント・コミットメッセージは日本語で書く
- 変更したら `cargo fmt` と `cargo clippy` を通し、`cargo test` が通ることを確かめてから報告する
- アプリの動きが変わる変更をしたら、上の確認のあとに `.\scripts\update.ps1` を実行し、Claude Code からいつも最新版が使えるようにする（利用者の指示）。アプリが起動し直すことを利用者に伝える
- 依存クレートを足すときは、何のために入れるかを利用者に伝える
- コミット・push は利用者に頼まれたときだけ行う

## 秘密情報の禁止事項

このリポジトリは GitHub で公開されている。API キー・トークンなどの秘密情報を、リポジトリに入れない。

- 本物の API キー・トークン・パスワードを、コード・テスト・README・コメント・コミットメッセージに書かない。テストでは `KEY-A` のような作り物の値だけを使う
- 秘密情報をプロジェクトのフォルダにファイルとして保存しない（メモ・ログ・設定ファイル・`.env` なども含む）。アプリが保存するのは Windows の資格情報マネージャーだけにする
- 実在する組織名・スペース名・ユーザー名・メールアドレスなど、利用者の環境を特定できる情報も書かない。例には `example.backlog.jp` のような架空の値を使う
- ログ・エラーメッセージ・画面に秘密情報を出さない（URL に入る場合は伏せる）
- コミットする前に `git diff --staged` で差分を見て、上のものが入っていないことを確かめる。入っていたらコミットせず、利用者に伝える
