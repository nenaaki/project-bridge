# project-bridge

## プロジェクト概要

Windows 用のデスクトップアプリ（Rust）。アプリの目的は、案件ごとにまとめた GitHub・Backlog・ローカルリポジトリ・共有フォルダをもとに、Claude Code へ必要な情報とツールを渡す **MCP ゲートウェイ**。

方針:

- 高度な機能は持たせない。AI がプロジェクトの状態を判断するための**事実を渡す**ところまでにし、評価や判定はしない
- 要件・仕様・設計・テストの理解は、GitHub のリポジトリの中のナレッジベースで行う。タスク・問答・自動で処理すべきことは、タスク管理（Backlog か GitHub の Issue）に集める
- ナレッジは読むだけ。機械的に作ったり直したりしない。共有フォルダは場所と有無だけを扱い、中の原本は読み書きしない
- **GitHub のルール・ブランチ保護・リポジトリの設定は、絶対に書き換えない**（利用者の指示）。書き換える処理やツールを作らず、開発の作業中に gh などで変えることもしない。GitHub への問い合わせは `github/api.rs` を通し、GET と GraphQL の query だけにする
- 原本と接続しているかは、プロジェクト自体の状態として扱う（ナレッジの `index.md` の `x-project-sources`）。切り離し済みなら、原本が見つからなくてもエラーにしない

実装済み: 土台、Backlog の課題の読み取り、プロジェクトの状態、案件のまとまりとつながりの図。後回し: Backlog への書き込み（アプリ側で確認してから）。保留: okfast（OKF 文書の検索）の組み込み

いまある機能（詳しくは README.md）:

- タスクトレイに常駐する（ウィンドウを閉じてもトレイに残り、トレイの「終了」で終える）
- Claude のサブスク（API ではなく claude.ai のアカウント）を使えるかを、Claude Code の CLI で確かめる
- GitHub のログイン状態を gh CLI で確かめ、アクセスできるリポジトリの一覧を出す
- Backlog のスペース（複数）に OAuth 2.0 か API キーで接続し、認証情報を Windows の資格情報マネージャーに保存する（API キーは使えなくなる見込みのため OAuth を加えた）
- 案件に名前を付け、Backlog のプロジェクト・GitHub のリポジトリ・共有フォルダをいくつでも入れ、つながりを図で示す。箱から箱へドラッグして線を引き（Backlog ↔ リポジトリ、共有フォルダ ↔ リポジトリ）、箱はアプリが並べる。線は対応を示すだけで、読める課題の範囲は変えない。1 つのリポジトリは 1 つの案件にだけ入る（フォルダから案件を 1 つに決めるため）
- 共有フォルダに変数名を付け、MCP の返事で「名前 = 場所」と伝える（`Case::share_names`）。人と PC で違う場所を、文書やスキルで同じ呼び名で指すためのもの。案件の中で重ならない。環境変数には入れず、文書の中の置き換えもしない
- Backlog のプロジェクトに、案件ごとの使い方（用途・閲覧範囲（自社・協力会社・顧客）・AI の書き込みの可否・メモ）を付け、MCP の返事に添える。読める課題の範囲は変えない。「未設定」を「自社だけ」や「可」と扱わない。書き込みのツールを作るときは、「可」のプロジェクトだけを対象にする
- リポジトリごとに、作業報告のもとにするもの（案件の Backlog のどれか、またはそのリポジトリの GitHub の Issue）を 1 つ決め、MCP の返事に添える（`Case::reports`。Backlog は線のあるものに限り、線を外すと設定も消える）。Issue は `github_issues` / `github_issue` で読む（タスク管理に入れたリポジトリだけ。書き込みはない）
- 図の左の列は「タスク管理」で、Backlog のプロジェクトか、案件のリポジトリの GitHub の Issue を入れる（`Case::issues`）。作業報告のもとを Issue にしたものは必ずここに入り、外すと設定も消える。公開リポジトリの Issue は誰でも読めることを画面と MCP の返事に出す
- リポジトリに、この PC の作業場所（ローカルリポジトリ。Windows・WSL。1 つのリポジトリに複数可）を登録し、ブランチや未コミットの変更を出す。git は読み取りだけに使う
- Claude Code から MCP のツール（いまのプロジェクト・プロジェクトの状態・Backlog の課題と GitHub の Issue の一覧・詳細）を使えるようにする。エディタの登録と設定の変更を頼むもののほかは、読み取りだけ
- 案件の設定（つながり・作業報告のもと・PR の運用・Backlog の用途と閲覧範囲とメモ）の変更を、AI が MCP の `propose_settings` でまとめて頼める（`cases/change.rs`・`gateway/settings.rs`）。利用者が画面で項目ごとに選んで承認するまで反映しない。AI の書き込みの可否は頼めないままにし、案件の外のものの名前は返さない
- リポジトリごとに、GitHub のブランチと PR のルール（既定のマージ先・PR が必須か・必須のチェック・マージの方法など）を読み、案件の画面に折りたたんで出し、`project_status` でも返す
- リポジトリごとに、ブランチと PR の運用（PR を使うか・マージ先・マージの方法）を、GitHub のルールが許す範囲から選べる（`cases/workflow.rs`・`Case::workflows`）。既定は PR とマージコミット。ルールに合わなくなっても勝手に変えず、合わないことを伝える
- Windows と WSL のディストリビューションごとに、Claude Code から使えるか（登録とつながり）を「接続の設定」と、作業場所の箱のバッジに出す（`claude/clients.rs`）。登録は変えない
- リポジトリの箱から、ナレッジのページのつながりの図を別のウィンドウで開ける（`ui/knowledge/`。表示は ultra-tree-view）。つながりの有無と本数だけを出し、直す候補などの評価や、独自の項目の意味の解釈はしない。つながりは、書いてある場所（本文か項目の名前）ごとに表示を切り替えられる
- 作業場所の箱から、Claude Code（ターミナルかデスクトップアプリ）とエディタを起動する（`launch/`）。利用者が押したときだけ起動し、指示文は渡さない。自動での起動や、MCP のツールからの起動は作らない（例外は、次の定時実行だけ）
- 案件ごとに、定時に実行するプロンプトを登録できる（`schedule/`・`state/schedules.rs`）。時刻になると、作業場所で `claude -p` を窓を出さずに実行し、結果を履歴に残す。できることはその場所の Claude Code の設定に従い、確認が要る操作は断る。予定を作り、変えるのは利用者が画面で行ったときだけにし、MCP のツールから作る・頼む道や、課題・Issue をきっかけに動かす処理を作らない
- エディタは、名前と Windows 用・WSL 用のコマンドで登録する（`launch/editor.rs`。VS Code と Zed は最初からあるもの）。シェルは通さない。AI は MCP の `register_editor` で登録を頼めるが、利用者が画面で承認するまで登録しない（`ui/proposals/editors.rs`）。承認を省く道を作らない
- 認証で WebView は使わない。ブラウザが要るときは標準ブラウザを開く

## GUI

- Zed から切り出された GUI ライブラリ **GPUI** を使う（crates.io の `gpui`。2026-12-15 時点で 0.3.0、Apache-2.0）
  - リポジトリ: https://github.com/zed-industries/gpui ／ ドキュメント: https://docs.rs/gpui ／ サイト: https://gpui.rs
- 対象は Windows だけ。Linux 向けの既定の feature（`wayland`・`x11`）は要らないので、入れるときは `default-features = false` にして必要な feature（`font-kit`・`windows-manifest` など）だけ選ぶ
- GPUI は版ごとに API が変わりやすい。書く前に、使っている版の docs.rs かリポジトリの examples で API を確かめる（記憶で書かない）。ソースは `~/.cargo/registry/src/*/gpui-0.3.0/` にある
- 部品集（ボタン・入力欄など）が要るときの候補は `gpui-component`。入れるかは利用者と決める（いまは入れていない。日本語を打つ入力欄は `ui/text_input.rs`。何行も打つところは `multiline` にする。接続の設定の入力欄は `ui/settings/plain_input.rs` の簡易版で、英数字・Backspace・Ctrl+V だけ）
- 細い箱の片側だけの `border_dashed` は描かれない。線は `canvas` と `PathBuilder` で描く（`ui/case/map/surface.rs` の `paint_curve`）
- `can_drop` が false の要素に落とすと、ドラッグしていたものは消え、外側の要素にも届かない。`can_drop` は使わず、どの要素も受け取って、中で何をするかを決める（`ui/case/map/`）
- GPUI は Windows では既定で「最後のウィンドウを閉じたら終了」する。トレイ常駐のため、トレイを出せたときは `QuitMode::Explicit` にしている

## 環境

- Rust **1.100**（edition 2024）。`rust-toolchain.toml` で固定している。gpui 0.3.0 が Rust 1.97 では未安定の機能を使うため
- ターゲットは `x86_64-pc-windows-gnu`。リンクと `windres`（gpui のマニフェストと、`build.rs` のアイコンの埋め込み）に WinLibs（MinGW-w64）を使う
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
  instance.rs      # アプリを 1 つだけ動かす決まりと、中継コマンドからの起動
  bin/project-bridge-mcp.rs  # 中継コマンド（Claude Code が起動する）
  main.rs          # 入口。トレイとウィンドウの開閉だけ
  tray.rs          # タスクトレイのアイコンとメニュー
  icon.rs          # アプリのアイコンの絵（トレイと、build.rs が exe に入れるもの）
  state/           # 画面から切り離した状態（GPUI の Entity）。mod.rs の AppState が一式を持つ
    claude.rs      #   Claude のサブスクを使えるか
    claude_code.rs #   Claude Code との連携（待ち受けと、使えるかの確認）
    github.rs      #   GitHub のログインと、読んだもの（リポジトリの一覧・ルール・Issue の数）
    backlog.rs     #   Backlog のスペースの登録と、プロジェクトの一覧
    knowledge.rs   #   ナレッジのつながり（図のウィンドウごと）
    launch.rs      #   作業場所での起動と、その設定
    schedules.rs   #   定時実行の予定・実行・履歴
    settings_requests.rs # AI から頼まれ、承認を待っている設定の変更案
    workspace.rs   #   案件と、作業場所・共有フォルダ（変えたらその場で保存する）
  ui/              # 画面。mod.rs は上の帯と画面の切り替え
    theme.rs       #   色
    widgets.rs     #   どの画面でも使う部品（ボタン・札など）
    text_input.rs  #   日本語（IME）を打てる入力欄（1 行か、multiline で何行でも）
    scroll.rs      #   ホイールで、画面全体と中の一覧のどちらを動かすかを決める
    proposals/     #   AI から頼まれたものを承認する欄（エディタの登録 editors.rs・案件の設定 settings.rs）
    settings/      #   接続の設定（サービスごとの欄と、キーを貼る簡易の入力欄 plain_input.rs）
    knowledge/     #   ナレッジのつながりの図のウィンドウ（画面 mod.rs・組み立て diagram.rs）
    case/          #   案件の画面
      drag.rs      #     図でつかめるものと、つなげる組
      forms/       #     開く欄（選ぶ・使い方・作業報告・共有フォルダの変数名）。同時に開くのは 1 つだけ
      map/         #     つながりの図（箱 cards.rs・並べ方の計算 layout.rs・組み立て scene.rs・線とマウス surface.rs）
      rules.rs     #     ブランチと PR のルールと運用
      schedules/   #     定時実行の予定と履歴（足す・変える欄 form.rs）
  gateway/         # ツールの依頼を受けて実行する（いまの案件 current.rs・状態の返事 report.rs・課題 tasks.rs・エディタの登録の依頼 editors.rs・設定の変更の依頼 settings.rs・登録コマンド relay.rs）
  backlog/         # Backlog（通信 client.rs・スペースの登録 spaces.rs・トークン tokens.rs・資格情報マネージャー secrets.rs・OAuth oauth.rs・課題 issues.rs）
  github/          # GitHub（問い合わせ api.rs。GET と GraphQL の query だけ・ログイン auth.rs・Issue issues.rs・ルール rules.rs）
  claude/          # Claude Code の CLI（サブスクの確認 auth.rs・Windows と WSL ごとの確認 clients.rs）
  cases/           # 案件（中身 case.rs・全体の決まり collection.rs・保存と移行 file.rs・使い方 usage.rs・PR の運用 workflow.rs・AI から頼まれる変更案 change.rs）
  local/           # ローカルリポジトリ（場所と git location.rs・WSL wsl.rs・状態 status.rs・リモートの見分け remotes.rs・関連付け registry.rs・落としたフォルダ dropped.rs）
  hidden.rs        # AI から頼まれたものに入っていてはいけない、画面に出ない文字
  issue_text.rs    # 課題と Issue を文章にするときの共通の決まり
  schedule/        # 定時に実行するプロンプト（予定 mod.rs・時刻の計算 clock.rs・実行 run.rs・履歴 history.rs）
  knowledge/       # リポジトリのナレッジ（OKF）の事実を集める（数える mod.rs・ページのつながり links.rs。どちらも git で読むだけ）
  launch/          # 作業場所で Claude Code とエディタを起動する（エディタの登録とコマンドは editor.rs）
  log.rs           # 起動・終了・エラーの記録（%APPDATA%\project-bridge\log.txt）
  store.rs         # 設定ファイル（%APPDATA%\project-bridge）の読み書きの共通処理
  cli.rs           # 外部コマンドを、コンソール窓を出さずに呼ぶ共通処理
scripts/update.ps1 # ふだん使う版を %USERPROFILE%\.project-bridge に置き、起動し直す
knowledge/         # このプロジェクトのナレッジ（OKF 0.3）。目的・決めたことと理由・実装の仕組み。入口は index.md
target/            # ビルド成果物（Git 管理外）
```

## 実装の決まりごと

- 依存は `ui` → `state` → 中の処理（`cases`・`github` など）の一方向にする。逆向きに知らせるときは、GPUI のイベント（`cx.emit`）を使う（クリックの処理中の Entity を親から触ると、二重の借用で落ちる）
- 保存や通信を伴う状態は `state/` に、選びかけ・入力しかけのものは `ui/` に置く。画面の部品は `ui/widgets.rs` に置き、特定の画面の型に依存させない
- 外部コマンドは `cli.rs` の `cli::run` / `cli::command` で呼ぶ（コンソール窓を出さない。`claude.cmd` のようなバッチファイルは `cmd /C` で呼ぶ）
- CLI の呼び出しや通信など時間のかかる処理は、UI スレッドで行わない。`state/mod.rs` の `run_in_background` で裏のスレッドに回す
- 資格情報マネージャーを使うテストは、サービス名が `project-bridge-test` になる（`#[cfg(test)]`）。アプリ本来の登録（`project-bridge`）には触れない
- 秘密情報でない設定（関連付けなど）は `%APPDATA%\project-bridge\` に JSON で保存する。テストは一時フォルダに書き、`cases::load` / `cases::load_or_migrate` / `cases::save`・`local::load` / `local::save`（本物の保存先）は使わない
- ログ（`log.rs`）には、アプリ自身の動きだけを書く。認証情報、課題・Issue の中身、サービスとのやり取りは書かない。panic は、文に処理中の文字列が入ることがあるので、場所だけを書く
- MCP のためにポートを開かない。中継コマンドは MCP のやり取りだけを受け持ち、認証情報やツールの中身は持たせない（`gateway/` に置く）
- ツールを足すときは `mcp.rs` の `tools` と `gateway/mod.rs` の `handle` の両方に書く。いまの案件に入っているもの以外には触れさせない
- アプリは、設定の保存先（`APPDATA`）ごとに 1 つだけ動く（`instance.rs`）。中継コマンドからの起動はエクスプローラーに頼み、直接起動しない（Claude のデスクトップアプリの中では、AppData の写しを読んでしまうため）
- パイプのやり取りの形を変えたら `ipc.rs` の `VERSION` を上げる
- WSL のリポジトリには WSL の中の git を使う（`local::Location`）。止まっている WSL を、利用者の操作なしに起動しない（定時実行は、予定ごとに許したときだけ）
- WSL が要るテストは `#[ignore]` にする。`local/` か `schedule/run.rs` を変えたら `cargo test -- --include-ignored` で動かす
- 案件のリポジトリ・プロジェクトは ID で持つ（名前は表示用の控え）。保存形式を変えるときは `cases/file.rs` の `FILE_VERSION` を上げる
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
